//! Tauri commands, the analysis thread and the live events.
//!
//! Events (all JSON, camelCase): `analysis-progress {sha, step, value, message}`,
//! `analysis-updated {sha, analysis}`, `tracks-changed {sha, trackNames, tracks}`,
//! `position {frame, state, sampleRate, error}`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mutor_engine::{Command, Direction, LoopRegion};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, Manager, State};

use crate::job::{JobEvent, needs_analysis, run_analysis};
use crate::library::{
    Session, library_root, load_session, read_json, save_session, sha256_file, song_dir,
};
use crate::player::{Player, TracksInfo};
use crate::worker::{Worker, analysis_dir};

const STEM_ORDER: [&str; 6] = ["vocals", "drums", "bass", "guitar", "piano", "other"];
const SAVE_EVERY: Duration = Duration::from_millis(500);
const MAX_TRACKS: usize = 64;

pub struct Song {
    pub sha: String,
    pub dir: PathBuf,
    pub source: PathBuf,
    pub track_names: Vec<String>,
    pub session: Session,
    dirty: bool,
    last_save: Instant,
}

pub struct AppState {
    pub player: Player,
    pub current: Mutex<Option<Song>>,
    /// Serialises "load tracks and make them current" between open_song and the analysis thread.
    load_lock: Mutex<()>,
    /// Shas with an analysis job in flight.
    running: Mutex<HashSet<String>>,
    pub stop: Arc<AtomicBool>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            player: Player::start(),
            current: Mutex::new(None),
            load_lock: Mutex::new(()),
            running: Mutex::new(HashSet::new()),
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Saves the session now if a change is pending.
    pub fn flush(&self) {
        if let Some(s) = lock(&self.current).as_mut().filter(|s| s.dirty) {
            save(s);
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn save(s: &mut Song) {
    if let Err(e) = save_session(&s.dir, &s.session) {
        eprintln!("cannot save session: {e}");
    }
    s.dirty = false;
    s.last_save = Instant::now();
}

#[derive(Deserialize, Debug, PartialEq)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum TransportCmd {
    Play,
    Pause,
    Stop,
    Seek { frame: u64 },
    Speed { value: f32 },
    Loop { start_frame: u64, end_frame: u64 },
    ClearLoop,
    Direction { reverse: bool },
    Gain { track: usize, value: f32 },
    Mute { track: usize, on: bool },
    Solo { track: usize, on: bool },
}

impl TransportCmd {
    pub fn to_command(&self) -> Command {
        match *self {
            Self::Play => Command::Play,
            Self::Pause => Command::Pause,
            Self::Stop => Command::Stop,
            Self::Seek { frame } => Command::Seek(frame),
            Self::Speed { value } => Command::SetSpeed(value),
            Self::Loop {
                start_frame,
                end_frame,
            } => Command::SetLoop(Some(LoopRegion {
                start: start_frame,
                end: end_frame,
            })),
            Self::ClearLoop => Command::SetLoop(None),
            Self::Direction { reverse } => Command::SetDirection(if reverse {
                Direction::Reverse
            } else {
                Direction::Forward
            }),
            Self::Gain { track, value } => Command::SetGain(track, value),
            Self::Mute { track, on } => Command::SetMute(track, on),
            Self::Solo { track, on } => Command::SetSolo(track, on),
        }
    }

    /// Mirrors the setting into the saved session; true if a saved field changed.
    fn record(&self, s: &mut Session, rate: u32) -> bool {
        fn set<T: Clone + PartialEq>(v: &mut Vec<T>, i: usize, x: T, default: T) -> bool {
            if i >= MAX_TRACKS {
                return false;
            }
            if v.len() <= i {
                v.resize(i + 1, default);
            }
            let changed = v[i] != x;
            v[i] = x;
            changed
        }
        match *self {
            Self::Speed { value } => std::mem::replace(&mut s.speed, value) != value,
            Self::Loop {
                start_frame,
                end_frame,
            } => {
                let l = Some((
                    frames_to_secs(start_frame, rate),
                    frames_to_secs(end_frame, rate),
                ));
                std::mem::replace(&mut s.loop_s, l) != l
            }
            Self::ClearLoop => s.loop_s.take().is_some(),
            Self::Gain { track, value } => set(&mut s.gains, track, value, 1.0),
            Self::Mute { track, on } => set(&mut s.muted, track, on, false),
            Self::Solo { track, on } => set(&mut s.soloed, track, on, false),
            _ => false,
        }
    }
}

pub fn secs_to_frames(secs: f64, rate: u32) -> u64 {
    (secs * rate as f64).round().max(0.0) as u64
}

pub fn frames_to_secs(frames: u64, rate: u32) -> f64 {
    frames as f64 / rate.max(1) as f64
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SongView {
    sha: String,
    analysis: Value,
    track_names: Vec<String>,
    tracks: TracksInfo,
    session: Session,
}

/// Absolute stem paths in `STEM_ORDER`, if analysis lists all six and they exist.
fn stem_paths(a: &Value, dir: &Path) -> Option<Vec<PathBuf>> {
    STEM_ORDER
        .iter()
        .map(|n| {
            let p = dir.join(a.get("stems")?.get(n)?.as_str()?);
            p.exists().then_some(p)
        })
        .collect()
}

fn stem_names() -> Vec<String> {
    STEM_ORDER
        .iter()
        .map(|n| n[..1].to_uppercase() + &n[1..])
        .collect()
}

/// Pushes the session's per-track and global settings to the player (defaults for unset tracks).
fn apply_session(player: &Player, s: &Session, tracks: usize) {
    let rate = player.sample_rate();
    let _ = player.send(Command::SetSpeed(s.speed));
    let _ = player.send(Command::SetLoop(s.loop_s.map(|(a, b)| LoopRegion {
        start: secs_to_frames(a, rate),
        end: secs_to_frames(b, rate),
    })));
    for i in 0..tracks {
        let _ = player.send(Command::SetGain(i, s.gains.get(i).copied().unwrap_or(1.0)));
        let _ = player.send(Command::SetMute(
            i,
            s.muted.get(i).copied().unwrap_or(false),
        ));
        let _ = player.send(Command::SetSolo(
            i,
            s.soloed.get(i).copied().unwrap_or(false),
        ));
    }
}

/// Per-track settings only make sense for the layout they were saved with.
fn reset_on_layout_change(s: &mut Session, names: &[String]) -> bool {
    if s.tracks == names {
        return false;
    }
    s.gains.clear();
    s.muted.clear();
    s.soloed.clear();
    s.tracks = names.to_vec();
    true
}

#[tauri::command]
pub async fn open_song(app: AppHandle, path: String) -> Result<SongView, String> {
    tauri::async_runtime::spawn_blocking(move || open_song_blocking(&app, path))
        .await
        .map_err(|e| e.to_string())?
}

fn open_song_blocking(app: &AppHandle, path: String) -> Result<SongView, String> {
    let state = app.state::<AppState>();
    let source = PathBuf::from(&path);
    let sha = sha256_file(&source).map_err(|e| format!("cannot read {path}: {e}"))?;
    let dir = song_dir(&library_root(), &sha);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut session = load_session(&dir).unwrap_or_else(|| Session::new(path.clone()));
    session.source = path;
    let analysis = read_json(&dir.join("analysis.json"));
    let (paths, track_names) = match analysis.as_ref().and_then(|a| stem_paths(a, &dir)) {
        Some(p) => (p, stem_names()),
        None => (vec![source.clone()], vec!["Mix".to_string()]),
    };
    let dirty = reset_on_layout_change(&mut session, &track_names);

    let (tracks, old) = {
        let _guard = lock(&state.load_lock);
        let _ = state.player.send(Command::Stop); // a reload must not resume the old song
        let tracks = state.player.load(&paths)?;
        apply_session(&state.player, &session, paths.len());
        let _ = state.player.send(Command::SetDirection(Direction::Forward));
        let _ = state.player.send(Command::Seek(0));
        let old = lock(&state.current).replace(Song {
            sha: sha.clone(),
            dir,
            source,
            track_names: track_names.clone(),
            session: session.clone(),
            dirty,
            last_save: Instant::now(),
        });
        (tracks, old)
    };
    if let Some(mut old) = old.filter(|o| o.dirty) {
        save(&mut old);
    }
    Ok(SongView {
        sha,
        analysis: analysis.unwrap_or(Value::Null),
        track_names,
        tracks,
        session,
    })
}

/// Removes the sha from the running set when the job ends, even on panic.
struct JobGuard<'a> {
    set: &'a Mutex<HashSet<String>>,
    sha: String,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        lock(self.set).remove(&self.sha);
    }
}

/// Starts analysis for the current song if incomplete and not already running. Idempotent.
/// The UI calls it after `open_song` resolves, so it already knows the sha for early events.
#[tauri::command]
pub fn start_analysis(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let (sha, dir, source) = match lock(&state.current).as_ref() {
        Some(s) => (s.sha.clone(), s.dir.clone(), s.source.clone()),
        None => return Err("no song open".into()),
    };
    if read_json(&dir.join("analysis.json")).is_some_and(|a| !needs_analysis(&a)) {
        return Ok(());
    }
    if !lock(&state.running).insert(sha.clone()) {
        return Ok(());
    }
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let _guard = JobGuard {
            set: &state.running,
            sha: sha.clone(),
        };
        analysis_thread(&app, sha, dir, source);
    });
    Ok(())
}

fn analysis_thread(app: &AppHandle, sha: String, dir: PathBuf, source: PathBuf) {
    let progress = |step: &str, value: f64, message: &str| {
        let _ = app.emit(
            "analysis-progress",
            json!({"sha": sha, "step": step, "value": value, "message": message}),
        );
    };
    let mut worker = match Worker::spawn(&analysis_dir()) {
        Ok(w) => w,
        Err(e) => return progress("worker", 0.0, &e),
    };
    let mut emit = |ev: JobEvent| match ev {
        JobEvent::Progress {
            step,
            value,
            message,
        } => progress(&step, value, &message),
        JobEvent::Updated(a) => {
            let _ = app.emit("analysis-updated", json!({"sha": sha, "analysis": a}));
            load_stems(app, &sha, &dir, &a);
        }
    };
    run_analysis(&mut worker, &source, &sha, &dir, &mut emit);
}

/// Swaps the "Mix" track for the stems when they first appear and this song is still current.
fn load_stems(app: &AppHandle, sha: &str, dir: &Path, a: &Value) {
    let Some(paths) = stem_paths(a, dir) else {
        return;
    };
    let state = app.state::<AppState>();
    let _guard = lock(&state.load_lock);
    let is_mix = lock(&state.current)
        .as_ref()
        .is_some_and(|s| s.sha == sha && s.track_names.len() == 1);
    if !is_mix {
        return;
    }
    let tracks = match state.player.load(&paths) {
        Ok(t) => t,
        Err(e) => {
            let _ = app.emit(
                "analysis-progress",
                json!({"sha": sha, "step": "stems", "value": 0.0, "message": e}),
            );
            return;
        }
    };
    let names = stem_names();
    if let Some(s) = lock(&state.current).as_mut() {
        // the reload restored position, speed, loop and direction itself
        s.dirty |= reset_on_layout_change(&mut s.session, &names);
        s.track_names = names.clone();
        apply_session(&state.player, &s.session, names.len());
    }
    let _ = app.emit(
        "tracks-changed",
        json!({"sha": sha, "trackNames": names, "tracks": tracks}),
    );
}

#[tauri::command(async)]
pub fn transport(state: State<'_, AppState>, cmd: TransportCmd) -> Result<(), String> {
    state.player.send(cmd.to_command())?;
    let rate = state.player.sample_rate();
    if let Some(s) = lock(&state.current).as_mut() {
        s.dirty |= cmd.record(&mut s.session, rate);
        if s.dirty && s.last_save.elapsed() >= SAVE_EVERY {
            save(s);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transport_cmd_maps_to_engine_command() {
        use TransportCmd as T;
        let l = LoopRegion { start: 10, end: 20 };
        let cases = [
            (T::Play, Command::Play),
            (T::Pause, Command::Pause),
            (T::Stop, Command::Stop),
            (T::Seek { frame: 5 }, Command::Seek(5)),
            (T::Speed { value: 0.5 }, Command::SetSpeed(0.5)),
            (
                T::Loop {
                    start_frame: 10,
                    end_frame: 20,
                },
                Command::SetLoop(Some(l)),
            ),
            (T::ClearLoop, Command::SetLoop(None)),
            (
                T::Direction { reverse: true },
                Command::SetDirection(Direction::Reverse),
            ),
            (
                T::Direction { reverse: false },
                Command::SetDirection(Direction::Forward),
            ),
            (
                T::Gain {
                    track: 2,
                    value: 0.5,
                },
                Command::SetGain(2, 0.5),
            ),
            (T::Mute { track: 1, on: true }, Command::SetMute(1, true)),
            (
                T::Solo {
                    track: 3,
                    on: false,
                },
                Command::SetSolo(3, false),
            ),
        ];
        for (t, c) in cases {
            assert_eq!(t.to_command(), c);
        }
    }

    #[test]
    fn transport_cmd_deserializes_from_ui_json() {
        let p = |s: &str| serde_json::from_str::<TransportCmd>(s).unwrap();
        assert_eq!(p(r#"{"type":"play"}"#), TransportCmd::Play);
        assert_eq!(p(r#"{"type":"clearLoop"}"#), TransportCmd::ClearLoop);
        assert_eq!(
            p(r#"{"type":"seek","frame":42}"#),
            TransportCmd::Seek { frame: 42 }
        );
        assert_eq!(
            p(r#"{"type":"loop","startFrame":1,"endFrame":9}"#),
            TransportCmd::Loop {
                start_frame: 1,
                end_frame: 9
            }
        );
        assert_eq!(
            p(r#"{"type":"direction","reverse":true}"#),
            TransportCmd::Direction { reverse: true }
        );
        assert_eq!(
            p(r#"{"type":"mute","track":2,"on":true}"#),
            TransportCmd::Mute { track: 2, on: true }
        );
        assert!(serde_json::from_str::<TransportCmd>(r#"{"type":"nope"}"#).is_err());
    }

    #[test]
    fn loop_seconds_to_frames_roundtrip() {
        assert_eq!(secs_to_frames(1.5, 48000), 72000);
        assert_eq!(frames_to_secs(72000, 48000), 1.5);
        let f = secs_to_frames(12.345678, 44100);
        assert!((frames_to_secs(f, 44100) - 12.345678).abs() < 1.0 / 44100.0);
    }

    #[test]
    fn record_updates_session() {
        let mut s = Session::new("x".into());
        assert!(TransportCmd::Mute { track: 2, on: true }.record(&mut s, 48000));
        assert_eq!(s.muted, vec![false, false, true]);
        TransportCmd::Loop {
            start_frame: 48000,
            end_frame: 96000,
        }
        .record(&mut s, 48000);
        assert_eq!(s.loop_s, Some((1.0, 2.0)));
        TransportCmd::Gain {
            track: 1000,
            value: 2.0,
        }
        .record(&mut s, 48000);
        assert!(s.gains.is_empty());
    }

    #[test]
    fn seek_and_play_do_not_dirty_the_session() {
        let mut s = Session::new("x".into());
        for c in [
            TransportCmd::Seek { frame: 9 },
            TransportCmd::Play,
            TransportCmd::Direction { reverse: true },
            TransportCmd::Speed { value: 1.0 },
        ] {
            assert!(!c.record(&mut s, 48000));
        }
        assert!(TransportCmd::Speed { value: 0.5 }.record(&mut s, 48000));
    }

    #[test]
    fn layout_change_resets_per_track_settings() {
        let mut s = Session::new("x".into());
        let mix = vec!["Mix".to_string()];
        assert!(reset_on_layout_change(&mut s, &mix));
        s.gains = vec![0.5];
        assert!(!reset_on_layout_change(&mut s, &mix));
        assert_eq!(s.gains, vec![0.5]);
        assert!(reset_on_layout_change(&mut s, &stem_names()));
        assert!(s.gains.is_empty());
    }

    #[test]
    fn job_guard_removes_sha_on_drop() {
        let set = Mutex::new(HashSet::from(["a".to_string()]));
        drop(JobGuard {
            set: &set,
            sha: "a".into(),
        });
        assert!(set.lock().unwrap().is_empty());
    }

    #[test]
    fn stem_names_are_capitalized_in_order() {
        assert_eq!(stem_names()[0], "Vocals");
        assert_eq!(stem_names()[5], "Other");
    }
}
