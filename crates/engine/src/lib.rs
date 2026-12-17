//! mutor real-time audio engine.

mod buffer;
mod command;
mod decode;
mod transport;

pub use buffer::AudioBuffer;
pub use command::{Direction, LoopRegion, PlayState, TrackId};
pub use decode::{DecodeError, decode_file};
pub use transport::{LOOP_FADE_MS, LoopError, Transport, loop_edge_gain};
