//! mutor real-time audio engine.

mod buffer;
mod command;
mod decode;
mod device;
mod mixer;
mod renderer;
mod stretch;
mod transport;

pub use buffer::AudioBuffer;
pub use command::{Command, Direction, LoopRegion, MAX_SPEED, MIN_SPEED, PlayState, TrackId};
pub use decode::{DecodeError, decode_file};
pub use device::{Engine, EngineError, default_output_sample_rate};
pub use mixer::Mixer;
pub use renderer::Renderer;
pub use stretch::Stretcher;
pub use transport::{LOOP_FADE_MS, LoopError, Transport, loop_edge_gain};
