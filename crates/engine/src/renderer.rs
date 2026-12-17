//! Turns commands into audio: drives the transport and mixer to fill output blocks.

use std::sync::Arc;

use crate::buffer::AudioBuffer;
use crate::command::{Command, LoopRegion, MAX_SPEED, MIN_SPEED, PlayState};
use crate::mixer::Mixer;
use crate::transport::{LOOP_FADE_MS, Transport, loop_edge_gain};

/// Renders interleaved stereo blocks. All storage is allocated in `new`.
pub struct Renderer {
    transport: Transport,
    mixer: Mixer,
    fade_frames: u64,
    speed: f32,
    #[allow(dead_code)] // used by the speed path (Task 13)
    input_scratch: Vec<f32>,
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
        }
    }

    pub fn apply(&mut self, cmd: Command) {
        match cmd {
            Command::Play => self.transport.play(),
            Command::Pause => self.transport.pause(),
            Command::Stop => self.transport.stop(),
            Command::Seek(frame) => self.transport.seek(frame),
            Command::SetDirection(direction) => self.transport.set_direction(direction),
            Command::SetLoop(region) => {
                // An invalid region is ignored, keeping the current loop.
                let _ = self.transport.set_loop(region);
            }
            Command::SetSpeed(speed) => self.speed = speed.clamp(MIN_SPEED, MAX_SPEED),
            Command::SetGain(id, gain) => self.mixer.set_gain(id, gain),
            Command::SetMute(id, muted) => self.mixer.set_mute(id, muted),
            Command::SetSolo(id, soloed) => self.mixer.set_solo(id, soloed),
        }
    }

    /// Fills `out` (interleaved stereo) at 1.0x speed; silence when nothing plays.
    pub fn render(&mut self, out: &mut [f32]) {
        let frames = out.len() / 2;
        self.mixer.begin_block(frames);
        let region = self.transport.loop_region();
        for (i, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (left, right) = match self.transport.next_frame() {
                Some(f) => {
                    let (l, r) = self.mixer.frame(i, f);
                    let gain = region.map_or(1.0, |reg| loop_edge_gain(f, reg, self.fade_frames));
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
