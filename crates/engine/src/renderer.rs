//! Turns commands into audio: drives the transport and mixer to fill output blocks.

use std::sync::Arc;

use crate::buffer::AudioBuffer;
use crate::command::{Command, Direction, LoopRegion, MAX_SPEED, MIN_SPEED, PlayState};
use crate::mixer::Mixer;
use crate::stretch::Stretcher;
use crate::transport::{Transport, fade_frames, loop_edge_gain};

/// A transport change that waits for the declick fade-out to reach silence.
#[derive(Clone, Copy)]
enum Pending {
    Pause,
    Stop,
    Seek(u64),
    Direction(Direction),
    /// A speed change across 1.0x, which switches between the direct path and the stretcher.
    Speed(f32),
}

/// Renders interleaved stereo blocks. All storage is allocated in `new`.
pub struct Renderer {
    transport: Transport,
    mixer: Mixer,
    /// Fade length in frames (5 ms): loop edges and declick.
    fade_frames: u32,
    /// Declick gain is `fade_pos / fade_frames`; it moves one step per frame.
    fade_pos: u32,
    fading_out: bool,
    pending: Option<Pending>,
    speed: f32,
    input_scratch: Vec<f32>,
    /// Interleaved pre-roll handed to the stretcher after a reposition.
    preroll: Vec<f32>,
    stretcher: Stretcher,
    max_block: usize,
}

impl Renderer {
    pub fn new(tracks: Vec<Arc<AudioBuffer>>, sample_rate: u32, max_block: usize) -> Self {
        let mixer = Mixer::new(tracks, sample_rate);
        let scratch_frames = (max_block as f32 * MAX_SPEED).ceil() as usize + 1;
        let mut stretcher = Stretcher::new(sample_rate);
        let preroll = vec![0.0; 2 * stretcher.preroll_frames()];
        // Seek sizes an internal buffer on first use; do it here, not in the audio callback.
        stretcher.seek(&preroll, 1.0);
        stretcher.reset();
        Self {
            transport: Transport::new(mixer.length()),
            mixer,
            fade_frames: fade_frames(sample_rate),
            fade_pos: 0,
            fading_out: false,
            pending: None,
            speed: 1.0,
            input_scratch: vec![0.0; 2 * scratch_frames],
            preroll,
            stretcher,
            max_block,
        }
    }

    pub fn apply(&mut self, cmd: Command) {
        let playing = self.transport.state() == PlayState::Playing;
        match cmd {
            Command::Play => {
                // Resuming during a pause/stop fade-out cancels it.
                if matches!(self.pending, Some(Pending::Pause | Pending::Stop)) {
                    self.pending = None;
                    self.fading_out = false;
                }
                if !playing {
                    self.fade_pos = 0;
                    self.transport.play();
                    self.reposition();
                }
            }
            Command::Pause if playing => self.defer(Pending::Pause),
            Command::Pause => self.transport.pause(),
            Command::Stop if playing => self.defer(Pending::Stop),
            Command::Stop => self.transport.stop(),
            Command::Seek(frame) if playing => self.defer(Pending::Seek(frame)),
            Command::Seek(frame) => self.run(Pending::Seek(frame)),
            Command::SetDirection(d) if playing => self.defer(Pending::Direction(d)),
            Command::SetDirection(d) => self.run(Pending::Direction(d)),
            Command::SetLoop(region) => {
                // An invalid region is ignored, keeping the current loop.
                let _ = self.transport.set_loop(region);
            }
            Command::SetSpeed(speed) => {
                let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
                if (speed == 1.0) == (self.speed == 1.0) {
                    // The stretcher keeps running, so a speed change is just a new ratio.
                    self.speed = speed;
                } else if playing {
                    self.defer(Pending::Speed(speed));
                } else {
                    self.run(Pending::Speed(speed));
                }
            }
            Command::SetGain(id, gain) => self.mixer.set_gain(id, gain),
            Command::SetMute(id, muted) => self.mixer.set_mute(id, muted),
            Command::SetSolo(id, soloed) => self.mixer.set_solo(id, soloed),
        }
    }

    /// Queues `next` to run when the fade-out reaches silence.
    fn defer(&mut self, next: Pending) {
        match (self.pending, next) {
            // The newer seek or stop supersedes the queued one; anything else runs the old one first.
            (Some(Pending::Seek(_)), Pending::Seek(_)) | (_, Pending::Stop) => {}
            (Some(old), _) => self.run(old),
            (None, _) => {}
        }
        self.pending = Some(next);
        self.fading_out = true;
    }

    fn run(&mut self, change: Pending) {
        match change {
            Pending::Pause => self.transport.pause(),
            Pending::Stop => self.transport.stop(),
            Pending::Seek(frame) => self.transport.seek(frame),
            Pending::Direction(d) => self.transport.set_direction(d),
            Pending::Speed(speed) => self.speed = speed,
        }
        self.reposition();
    }

    /// Restarts the stretcher at the transport position, fed with the audio just before it,
    /// so output starts at once instead of after the stretcher's latency of silence.
    fn reposition(&mut self) {
        if self.speed == 1.0 {
            return;
        }
        self.stretcher.reset();
        let position = self.transport.position();
        let frames = self.preroll.len() as u64 / 2;
        let reverse = self.transport.direction() == Direction::Reverse;
        for (k, pair) in self.preroll.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let k = k as u64;
            // Frames in playback order, ending right before the next frame to be read.
            let frame = if reverse {
                Some(position + frames - 1 - k)
            } else {
                (position + k).checked_sub(frames)
            };
            let (left, right) = frame.map_or((0.0, 0.0), |f| self.mixer.frame(f));
            pair[0] = left;
            pair[1] = right;
        }
        self.stretcher.seek(&self.preroll, f64::from(self.speed));
    }

    /// Fills `out` (interleaved stereo) at the current speed; silence when nothing plays.
    ///
    /// Requires an even `out.len()` and `out.len() / 2 <= max_block`.
    pub fn render(&mut self, out: &mut [f32]) {
        debug_assert!(
            out.len().is_multiple_of(2),
            "out must be interleaved stereo"
        );
        debug_assert!(out.len() / 2 <= self.max_block, "block exceeds max_block");
        if self.speed == 1.0 {
            self.fill(out);
            return;
        }
        let m = ((out.len() / 2) as f32 * self.speed).round() as usize;
        if m == 0 {
            out.fill(0.0);
            return;
        }
        // Taken (not cloned) so `fill` can borrow `self`; no allocation, put back below.
        let mut input = std::mem::take(&mut self.input_scratch);
        self.fill(&mut input[..2 * m]);
        self.stretcher.process(&input[..2 * m], out);
        self.input_scratch = input;
    }

    /// Writes `dst.len() / 2` frames from the transport and mixer into `dst`.
    fn fill(&mut self, dst: &mut [f32]) {
        self.mixer.begin_block();
        let fade = u64::from(self.fade_frames);
        for pair in dst.as_chunks_mut::<2>().0.iter_mut() {
            if self.fading_out && self.fade_pos == 0 {
                self.fading_out = false;
                if let Some(change) = self.pending.take() {
                    self.run(change);
                }
            }
            let declick = self.fade_pos as f32 / self.fade_frames as f32;
            if self.fading_out {
                self.fade_pos = self.fade_pos.saturating_sub(1);
            } else if self.fade_pos < self.fade_frames {
                self.fade_pos += 1;
            }
            (pair[0], pair[1]) = match self.transport.next_frame() {
                Some(f) => {
                    self.mixer.advance();
                    let (l, r) = self.mixer.frame(f);
                    let gain = self.transport.loop_region().map_or(1.0, |reg| {
                        // The trailing edge always fades; the leading one only after a wrap.
                        let wrapped = self.transport.wrapped();
                        let forward = self.transport.direction() == Direction::Forward;
                        loop_edge_gain(f, reg, fade, !forward || wrapped, forward || wrapped)
                    });
                    (l * gain * declick, r * gain * declick)
                }
                None => (0.0, 0.0),
            };
        }
    }

    pub fn position(&self) -> u64 {
        self.transport.position()
    }

    pub fn state(&self) -> PlayState {
        self.transport.state()
    }

    pub fn loop_region(&self) -> Option<LoopRegion> {
        self.transport.loop_region()
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }
}
