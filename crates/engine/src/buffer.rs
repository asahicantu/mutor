/// Decoded stereo audio: 32-bit float samples, one entry per frame per channel.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl AudioBuffer {
    pub fn frames(&self) -> u64 {
        self.left.len() as u64
    }
}
