//! Turns commands into audio: drives the transport and mixer to fill output blocks.

use std::sync::Arc;

use crate::buffer::AudioBuffer;
use crate::command::{Command, LoopRegion, MAX_SPEED, MIN_SPEED, PlayState};
use crate::mixer::Mixer;
use crate::stretch::Stretcher;
use crate::transport::{LOOP_FADE_MS, Transport, loop_edge_gain};

/// Renders interleaved stereo blocks. All storage is allocated in `new`.
pub struct Renderer {
    transport: Transport,
    mixer: Mixer,
    fade_frames: u64,
    speed: f32,
    input_scratch: Vec<f32>,
    stretcher: Stretcher,
    max_block: usize,
}

impl Renderer {
    pub fn new(tracks: Vec<Arc<AudioBuffer>>, sample_rate: u32, max_block: usize) -> Self {
        let mixer = Mixer::new(tracks);
        let scratch_frames = (max_block as f32 * MAX_SPEED).ceil() as usize + 1;
        Self {
            transport: Transport::new(mixer.length()),
            mixer,
            fade_frames: u64::from(sample_rate) * u64::from(LOOP_FADE_MS) / 1000,
            speed: 1.0,
            input_scratch: vec![0.0; 2 * scratch_frames],
            stretcher: Stretcher::new(sample_rate),
            max_block,
        }
    }

    pub fn apply(&mut self, cmd: Command) {
        match cmd {
            Command::Play => self.transport.play(),
            Command::Pause => self.transport.pause(),
            Command::Stop => self.transport.stop(),
            Command::Seek(frame) => {
                self.transport.seek(frame);
                self.stretcher.reset();
            }
            Command::SetDirection(direction) => {
                self.transport.set_direction(direction);
                self.stretcher.reset();
            }
            Command::SetLoop(region) => {
                // An invalid region is ignored, keeping the current loop.
                let _ = self.transport.set_loop(region);
            }
            Command::SetSpeed(speed) => {
                let speed = speed.clamp(MIN_SPEED, MAX_SPEED);
                if speed != self.speed {
                    self.speed = speed;
                    self.stretcher.reset();
                }
            }
            Command::SetGain(id, gain) => self.mixer.set_gain(id, gain),
            Command::SetMute(id, muted) => self.mixer.set_mute(id, muted),
            Command::SetSolo(id, soloed) => self.mixer.set_solo(id, soloed),
        }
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
            Self::fill(&mut self.transport, &mut self.mixer, self.fade_frames, out);
            return;
        }
        let m = ((out.len() / 2) as f32 * self.speed).round() as usize;
        if m == 0 {
            out.fill(0.0);
            return;
        }
        let input = &mut self.input_scratch[..2 * m];
        Self::fill(
            &mut self.transport,
            &mut self.mixer,
            self.fade_frames,
            input,
        );
        self.stretcher.process(input, out);
    }

    /// Writes `dst.len() / 2` frames from the transport and mixer into `dst`.
    fn fill(transport: &mut Transport, mixer: &mut Mixer, fade_frames: u64, dst: &mut [f32]) {
        mixer.begin_block(dst.len() / 2);
        let region = transport.loop_region();
        for (i, pair) in dst.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (left, right) = match transport.next_frame() {
                Some(f) => {
                    let (l, r) = mixer.frame(i, f);
                    let gain = region.map_or(1.0, |reg| loop_edge_gain(f, reg, fade_frames));
                    (l * gain, r * gain)
                }
                None => (0.0, 0.0),
            };
            pair[0] = left;
            pair[1] = right;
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
