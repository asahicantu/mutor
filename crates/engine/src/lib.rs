//! mutor real-time audio engine.

mod buffer;
mod decode;

pub use buffer::AudioBuffer;
pub use decode::{DecodeError, decode_file};
