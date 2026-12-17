#![allow(dead_code)]

use std::f32::consts::TAU;
use std::path::Path;

/// Writes a 16-bit PCM WAV holding a sine wave at amplitude 0.5, identical on every channel.
pub fn write_sine(path: &Path, freq_hz: f32, secs: f32, rate: u32, channels: u16) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    let frames = (secs * rate as f32).round() as u32;
    for n in 0..frames {
        let s = 0.5 * (TAU * freq_hz * n as f32 / rate as f32).sin();
        let sample = (s * i16::MAX as f32) as i16;
        for _ in 0..channels {
            writer.write_sample(sample).unwrap();
        }
    }
    writer.finalize().unwrap();
}
