//! Player thread: owns the (non-Send) engine, reloads tracks while keeping the transport settings.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use mutor_engine::{
    AudioBuffer, Command, Direction, Engine, LoopRegion, PlayState, decode_file,
    default_output_sample_rate,
};
use serde::Serialize;

const PEAK_BUCKETS: usize = 4000;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct TracksInfo {
    pub sample_rate: u32,
    pub frames: u64,
    pub peaks: Vec<Vec<f32>>,
}

/// Max of |left| and |right| per bucket; `buckets` values.
pub fn peaks(buf: &AudioBuffer, buckets: usize) -> Vec<f32> {
    let n = buf.left.len();
    let at = |i: usize| buf.left[i].abs().max(buf.right[i].abs());
    (0..buckets)
        .map(|b| {
            if n <= buckets {
                return if b < n { at(b) } else { 0.0 };
            }
            let (s, e) = (b * n / buckets, (b + 1) * n / buckets);
            (s..e).map(at).fold(0.0, f32::max)
        })
        .collect()
}

enum Msg {
    Load(Vec<Arc<AudioBuffer>>, SyncSender<Result<(), String>>),
    Cmd(Command),
    Quit,
}

pub struct Player {
    tx: Sender<Msg>,
    position: Arc<AtomicU64>,
    state: Arc<AtomicU8>,
    rate: Result<u32, String>,
    error: Arc<Mutex<Option<String>>>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Player {
    pub fn start() -> Player {
        let (tx, rx) = mpsc::channel();
        let position = Arc::new(AtomicU64::new(0));
        let state = Arc::new(AtomicU8::new(0));
        let error = Arc::new(Mutex::new(None));
        let rate = default_output_sample_rate().map_err(|e| e.to_string());
        let (p, s, e) = (position.clone(), state.clone(), error.clone());
        let thread = std::thread::spawn(move || run(rx, p, s, e));
        Player {
            tx,
            position,
            state,
            rate,
            error,
            thread: Mutex::new(Some(thread)),
        }
    }

    fn post(&self, msg: Msg) -> Result<(), String> {
        self.tx
            .send(msg)
            .map_err(|_| "player thread stopped".to_string())
    }

    pub fn load(&self, paths: &[PathBuf]) -> Result<TracksInfo, String> {
        let rate = self.rate.clone()?;
        let bufs = paths
            .iter()
            .map(|p| {
                decode_file(p, rate)
                    .map(Arc::new)
                    .map_err(|e| e.to_string())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let info = TracksInfo {
            sample_rate: rate,
            frames: bufs.iter().map(|b| b.frames()).max().unwrap_or(0),
            peaks: bufs.iter().map(|b| peaks(b, PEAK_BUCKETS)).collect(),
        };
        let (rtx, rrx) = mpsc::sync_channel(1);
        self.post(Msg::Load(bufs, rtx))?;
        rrx.recv()
            .map_err(|_| "player thread stopped".to_string())??;
        Ok(info)
    }

    pub fn send(&self, cmd: Command) -> Result<(), String> {
        self.post(Msg::Cmd(cmd))
    }

    pub fn position(&self) -> u64 {
        self.position.load(Ordering::Relaxed)
    }

    pub fn state(&self) -> PlayState {
        match self.state.load(Ordering::Relaxed) {
            1 => PlayState::Playing,
            2 => PlayState::Paused,
            _ => PlayState::Stopped,
        }
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate.clone().unwrap_or(0)
    }

    pub fn last_error(&self) -> Option<String> {
        self.error.lock().ok().and_then(|e| e.clone())
    }
}

impl Player {
    /// Stops the player thread (and the device). Needed because Tauri exits the process
    /// without dropping managed state.
    pub fn shutdown(&self) {
        let _ = self.post(Msg::Quit);
        if let Some(t) = self.thread.lock().ok().and_then(|mut t| t.take()) {
            let _ = t.join();
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Transport settings remembered so a reload can restore them.
struct Settings {
    speed: f32,
    direction: Direction,
    looped: Option<LoopRegion>,
    gain: HashMap<usize, f32>,
    mute: HashMap<usize, bool>,
    solo: HashMap<usize, bool>,
    playing: bool,
}

impl Settings {
    fn record(&mut self, cmd: Command) {
        match cmd {
            Command::Play => self.playing = true,
            Command::Pause | Command::Stop => self.playing = false,
            Command::SetDirection(d) => self.direction = d,
            Command::SetLoop(l) => self.looped = l,
            Command::SetSpeed(s) => self.speed = s,
            Command::SetGain(i, g) => {
                self.gain.insert(i, g);
            }
            Command::SetMute(i, m) => {
                self.mute.insert(i, m);
            }
            Command::SetSolo(i, s) => {
                self.solo.insert(i, s);
            }
            Command::Seek(_) => {}
        }
    }

    /// Commands that restore the settings on a new engine with `len` frames and `tracks` tracks.
    fn replay(&self, prev_pos: u64, len: u64, tracks: usize) -> Vec<Command> {
        let mut c = vec![
            Command::SetSpeed(self.speed),
            Command::SetDirection(self.direction),
        ];
        let l = self.looped.map(|l| LoopRegion {
            start: l.start,
            end: l.end.min(len),
        });
        if let Some(l) = l.filter(|l| l.start < l.end) {
            c.push(Command::SetLoop(Some(l)));
        }
        c.extend(
            self.gain
                .iter()
                .filter(|(i, _)| **i < tracks)
                .map(|(i, g)| Command::SetGain(*i, *g)),
        );
        c.extend(
            self.mute
                .iter()
                .filter(|(i, _)| **i < tracks)
                .map(|(i, m)| Command::SetMute(*i, *m)),
        );
        c.extend(
            self.solo
                .iter()
                .filter(|(i, _)| **i < tracks)
                .map(|(i, s)| Command::SetSolo(*i, *s)),
        );
        c.push(Command::Seek(prev_pos.min(len.saturating_sub(1))));
        if self.playing {
            c.push(Command::Play);
        }
        c
    }
}

fn run(
    rx: Receiver<Msg>,
    position: Arc<AtomicU64>,
    state: Arc<AtomicU8>,
    error: Arc<Mutex<Option<String>>>,
) {
    let mut engine: Option<Engine> = None;
    // set after a reload; the mirror is not updated until the new engine reports Playing or 100 ms pass
    let mut fresh: Option<Instant> = None;
    let mut s = Settings {
        speed: 1.0,
        direction: Direction::Forward,
        looped: None,
        gain: HashMap::new(),
        mute: HashMap::new(),
        solo: HashMap::new(),
        playing: false,
    };
    let set_err = |e: String| {
        if let Ok(mut g) = error.lock() {
            *g = Some(e);
        }
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(10)) {
            Ok(Msg::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(Msg::Cmd(cmd)) => {
                s.record(cmd);
                if let Some(Err(e)) = engine.as_mut().map(|en| en.send(cmd)) {
                    set_err(e.to_string());
                }
            }
            Ok(Msg::Load(bufs, reply)) => {
                // fade out first so the swap does not cut the audio; the settings still say playing
                if let Some(e) = engine.as_mut().filter(|e| e.state() == PlayState::Playing) {
                    let _ = e.send(Command::Pause);
                    std::thread::sleep(Duration::from_millis(20));
                }
                let prev = engine.as_ref().map_or(0, |e| e.position());
                engine = None; // release the device before opening it again
                let len = bufs.iter().map(|b| b.frames()).max().unwrap_or(0);
                let n = bufs.len();
                let res = Engine::start(bufs)
                    .map_err(|e| e.to_string())
                    .map(|mut en| {
                        for c in s.replay(prev, len, n) {
                            if let Err(e) = en.send(c) {
                                set_err(e.to_string());
                            }
                        }
                        engine = Some(en);
                    });
                if res.is_ok() {
                    if let Ok(mut g) = error.lock() {
                        *g = None;
                    }
                    // the mirror must not show 0 / Stopped while the new engine warms up
                    position.store(prev.min(len.saturating_sub(1)), Ordering::Relaxed);
                    fresh = Some(Instant::now());
                } else {
                    state.store(0, Ordering::Relaxed);
                    position.store(0, Ordering::Relaxed);
                }
                let _ = reply.send(res);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        if fresh.is_some_and(|t| {
            t.elapsed() > Duration::from_millis(100)
                || engine
                    .as_ref()
                    .is_some_and(|e| e.state() == PlayState::Playing)
        }) {
            fresh = None;
        }
        if let (Some(e), None) = (&engine, fresh) {
            position.store(e.position(), Ordering::Relaxed);
            let st = e.state();
            // natural end: a later reload must not auto-play from the end
            if st == PlayState::Stopped && state.load(Ordering::Relaxed) == 1 {
                s.playing = false;
            }
            state.store(
                match st {
                    PlayState::Stopped => 0,
                    PlayState::Playing => 1,
                    PlayState::Paused => 2,
                },
                Ordering::Relaxed,
            );
            if let Some(m) = e.last_error() {
                set_err(m);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[allow(dead_code)]
    fn player_is_send_sync() {
        fn ok<T: Send + Sync>() {}
        ok::<Player>();
    }

    fn buf(l: Vec<f32>, r: Vec<f32>) -> AudioBuffer {
        AudioBuffer {
            sample_rate: 48000,
            left: l,
            right: r,
        }
    }

    #[test]
    fn peaks_bucket_max() {
        let b = buf(vec![0.1, -0.5, 0.2, 0.0], vec![0.0, 0.0, -0.9, 0.3]);
        assert_eq!(peaks(&b, 2), vec![0.5, 0.9]);
        // fewer frames than buckets: one frame per bucket, rest zero
        assert_eq!(peaks(&b, 6), vec![0.1, 0.5, 0.9, 0.3, 0.0, 0.0]);
    }

    #[test]
    fn peaks_empty_buffer() {
        assert_eq!(peaks(&buf(vec![], vec![]), 4), vec![0.0; 4]);
    }

    fn sine(dir: &Path, name: &str, secs: u32) -> PathBuf {
        let path = dir.join(name);
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 44100,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(&path, spec).unwrap();
        for i in 0..44100 * secs {
            let v = (i as f32 * 440.0 * std::f32::consts::TAU / 44100.0).sin() * 0.3;
            w.write_sample((v * i16::MAX as f32) as i16).unwrap();
        }
        w.finalize().unwrap();
        path
    }

    fn wait(ms: u64) {
        std::thread::sleep(Duration::from_millis(ms));
    }

    #[test]
    #[ignore]
    fn device_load_and_play_advances_position() {
        let dir = tempfile::tempdir().unwrap();
        let p = Player::start();
        let info = p.load(&[sine(dir.path(), "a.wav", 3)]).unwrap();
        assert_eq!(info.peaks.len(), 1);
        assert_eq!(info.peaks[0].len(), PEAK_BUCKETS);
        p.send(Command::Play).unwrap();
        wait(300);
        assert_eq!(p.state(), PlayState::Playing);
        assert!(p.position() > 0);
    }

    #[test]
    #[ignore]
    fn device_reload_does_not_jump_to_start() {
        let dir = tempfile::tempdir().unwrap();
        let p = Player::start();
        p.load(&[sine(dir.path(), "a.wav", 5)]).unwrap();
        p.send(Command::Play).unwrap();
        wait(500);
        let old = p.position();
        assert!(old > 0);
        p.load(&[sine(dir.path(), "a.wav", 5), sine(dir.path(), "b.wav", 5)])
            .unwrap();
        let now = p.position();
        assert!(now + p.sample_rate() as u64 / 20 >= old, "{now} < {old}");
        wait(200);
        assert_eq!(p.state(), PlayState::Playing);
        assert!(p.position() >= old);
    }

    #[test]
    #[ignore]
    fn device_reload_keeps_position_and_speed() {
        let dir = tempfile::tempdir().unwrap();
        let p = Player::start();
        p.load(&[sine(dir.path(), "a.wav", 3)]).unwrap();
        p.send(Command::SetSpeed(0.5)).unwrap();
        p.send(Command::Play).unwrap();
        wait(300);
        let old = p.position();
        p.load(&[sine(dir.path(), "a.wav", 3), sine(dir.path(), "b.wav", 3)])
            .unwrap();
        wait(50);
        let p1 = p.position();
        assert!(p1 >= old, "{p1} < {old}");
        assert_eq!(p.state(), PlayState::Playing);
        wait(300);
        let adv = (p.position() - p1) as f64;
        let expect = p.sample_rate() as f64 * 0.3 * 0.5;
        assert!(
            (adv - expect).abs() < expect * 0.3,
            "advance {adv}, expected {expect}"
        );
    }

    #[test]
    fn load_without_device_is_err_not_panic() {
        let p = Player::start();
        if p.sample_rate() == 0 {
            assert!(p.load(&[]).is_err());
        }
    }
}
