//! Turns commands into audio: drives the transport and mixer to fill output blocks.

use std::sync::Arc;

use crate::buffer::AudioBuffer;
use crate::command::{Command, Direction, LoopRegion, MAX_SPEED, MIN_SPEED, PlayState};
use crate::mixer::Mixer;
use crate::stretch::Stretcher;
use crate::transport::{Transport, fade_frames, loop_edge_gain};

#[derive(Clone, Copy, PartialEq)]
enum Halt {
    Pause,
    Stop,
}

/// Transport changes that wait for the output to fade to silence. Commands merge here
/// (a repeated kind replaces the queued one) and all apply together at the silent point.
#[derive(Default)]
struct Pending {
    halt: Option<Halt>,
    seek: Option<u64>,
    direction: Option<Direction>,
    /// A speed change across 1.0x, which switches between the direct path and the stretcher.
    speed: Option<f32>,
}

impl Pending {
    fn is_empty(&self) -> bool {
        self.halt.is_none()
            && self.seek.is_none()
            && self.direction.is_none()
            && self.speed.is_none()
    }
}

/// Renders interleaved stereo blocks. All storage is allocated in `new`.
pub struct Renderer {
    transport: Transport,
    mixer: Mixer,
    /// Fade length in frames (5 ms): loop edges and declick.
    fade_frames: u32,
    /// Output declick gain is `fade_pos / fade_frames`; it moves one step per output frame
    /// toward 1 (`fade_up`) or 0. It stays at 0 after a pause or stop until Play.
    fade_pos: u32,
    fade_up: bool,
    pending: Pending,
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
        let stretcher = Stretcher::new(sample_rate);
        Self {
            transport: Transport::new(mixer.length()),
            mixer,
            fade_frames: fade_frames(sample_rate),
            fade_pos: 0,
            fade_up: true,
            pending: Pending::default(),
            speed: 1.0,
            input_scratch: vec![0.0; 2 * scratch_frames],
            preroll: vec![0.0; 2 * stretcher.preroll_frames()],
            stretcher,
            max_block,
        }
    }

    pub fn apply(&mut self, cmd: Command) {
        let playing = self.transport.state() == PlayState::Playing;
        match cmd {
            Command::Play => self.play(playing),
            Command::Pause if playing => {
                self.pending.halt = self.pending.halt.or(Some(Halt::Pause));
                self.fade_up = false;
            }
            Command::Pause => self.transport.pause(),
            Command::Stop if playing => {
                self.pending.halt = Some(Halt::Stop);
                self.pending.seek = None;
                self.fade_up = false;
            }
            Command::Stop => self.transport.stop(),
            Command::Seek(frame) if playing => {
                self.pending.seek = Some(frame);
                self.fade_up = false;
            }
            Command::Seek(frame) => self.transport.seek(frame),
            Command::SetDirection(d) if playing => {
                self.pending.direction = Some(d);
                self.fade_up = false;
            }
            Command::SetDirection(d) => self.transport.set_direction(d),
            Command::SetLoop(region) => {
                // An invalid region is ignored, keeping the current loop.
                let _ = self.transport.set_loop(region);
            }
            Command::SetSpeed(speed) => self.set_speed(speed.clamp(MIN_SPEED, MAX_SPEED), playing),
            Command::SetGain(id, gain) => self.mixer.set_gain(id, gain),
            Command::SetMute(id, muted) => self.mixer.set_mute(id, muted),
            Command::SetSolo(id, soloed) => self.mixer.set_solo(id, soloed),
        }
    }

    fn play(&mut self, playing: bool) {
        if playing {
            // Play during a pause/stop fade-out cancels it; a stop still rewinds.
            match self.pending.halt.take() {
                Some(Halt::Stop) => {
                    self.pending.seek = Some(
                        self.transport
                            .loop_region()
                            .map_or(0, |region| region.start),
                    );
                }
                Some(Halt::Pause) | None => {}
            }
            // A queued seek, direction or speed change still waits for silence.
            self.fade_up = self.pending.is_empty();
        } else {
            self.fade_pos = 0;
            self.fade_up = true;
            self.transport.play();
            self.reposition();
        }
    }

    fn set_speed(&mut self, speed: f32, playing: bool) {
        let current = self.pending.speed.unwrap_or(self.speed);
        if (speed == 1.0) != (current == 1.0) && playing {
            self.pending.speed = Some(speed);
            self.fade_up = false;
        } else if self.pending.speed.is_some() {
            self.pending.speed = Some(speed);
        } else {
            // Within one side of 1.0x the stretcher keeps running: just a new ratio.
            self.speed = speed;
            if !playing && current != speed {
                self.reposition();
            }
        }
    }

    /// Runs every queued change at the silent point, then fades back in unless halted.
    fn run_pending(&mut self) {
        let pending = std::mem::take(&mut self.pending);
        if let Some(speed) = pending.speed {
            self.speed = speed;
        }
        if let Some(direction) = pending.direction {
            self.transport.set_direction(direction);
        }
        match pending.halt {
            Some(Halt::Pause) => self.transport.pause(),
            Some(Halt::Stop) => self.transport.stop(),
            None => {}
        }
        if let Some(frame) = pending.seek {
            self.transport.seek(frame);
        }
        // After a pause or stop the output stays silent until Play.
        if self.transport.state() == PlayState::Playing {
            self.reposition();
            self.fade_up = true;
        }
    }

    /// Restarts the stretcher at the transport position, fed with the audio just before it,
    /// so output starts at once instead of after the stretcher's latency of silence.
    /// The pre-roll is full level; the caller's output fade-in hides its start.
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
        let mut rest = out;
        while !rest.is_empty() {
            let frames = rest.len() / 2;
            let waiting = !self.fade_up && !self.pending.is_empty();
            // Split the block just after the frame whose gain reaches 0, so queued changes
            // run at that frame and the rest of the block already plays their result.
            let take = if waiting && (self.fade_pos as usize) < frames {
                self.fade_pos as usize + 1
            } else {
                frames
            };
            let (head, tail) = rest.split_at_mut(2 * take);
            self.render_part(head);
            if waiting && self.fade_pos == 0 {
                self.run_pending();
            }
            rest = tail;
        }
    }

    fn render_part(&mut self, out: &mut [f32]) {
        if self.speed == 1.0 {
            self.fill(out);
        } else {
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
        self.declick(out);
    }

    /// Scales `out` by the declick gain, one step per frame.
    fn declick(&mut self, out: &mut [f32]) {
        for pair in out.as_chunks_mut::<2>().0.iter_mut() {
            let gain = self.fade_pos as f32 / self.fade_frames as f32;
            pair[0] *= gain;
            pair[1] *= gain;
            if self.fade_up {
                self.fade_pos = (self.fade_pos + 1).min(self.fade_frames);
            } else {
                self.fade_pos = self.fade_pos.saturating_sub(1);
            }
        }
    }

    /// Writes `dst.len() / 2` frames from the transport and mixer into `dst`.
    fn fill(&mut self, dst: &mut [f32]) {
        self.mixer.begin_block();
        let fade = u64::from(self.fade_frames);
        for pair in dst.as_chunks_mut::<2>().0.iter_mut() {
            (pair[0], pair[1]) = match self.transport.next_frame() {
                Some(f) => {
                    self.mixer.advance();
                    let (l, r) = self.mixer.frame(f);
                    let gain = self.transport.loop_region().map_or(1.0, |reg| {
                        // The trailing edge always fades; the leading one only after a wrap.
                        let wrapped = self.transport.wrapped();
                        let forward = self.transport.direction() == Direction::Forward;
                        let fade_start = !forward || wrapped;
                        let fade_end = forward || wrapped;
                        loop_edge_gain(f, reg, fade, fade_start, fade_end)
                    });
                    (l * gain, r * gain)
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
