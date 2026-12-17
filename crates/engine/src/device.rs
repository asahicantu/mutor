//! Audio output: a cpal stream whose callback drives the `Renderer`.

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{OutputCallbackInfo, SampleFormat};
use rtrb::{Producer, RingBuffer};

use crate::buffer::AudioBuffer;
use crate::command::{Command, PlayState};
use crate::renderer::Renderer;

const QUEUE_LEN: usize = 256;
/// Scratch size: larger than any device callback, so each one renders in a single chunk.
const MAX_BLOCK_CAP: usize = 16_384;

#[derive(thiserror::Error, Debug)]
pub enum EngineError {
    #[error("no output device")]
    NoOutputDevice,
    #[error("audio device: {0}")]
    Device(String),
    #[error("command queue full")]
    QueueFull,
}

fn dev_err(e: impl std::fmt::Display) -> EngineError {
    EngineError::Device(e.to_string())
}

fn default_device() -> Result<cpal::Device, EngineError> {
    cpal::default_host()
        .default_output_device()
        .ok_or(EngineError::NoOutputDevice)
}

/// Sample rate of the default output device.
pub fn default_output_sample_rate() -> Result<u32, EngineError> {
    let config = default_device()?.default_output_config().map_err(dev_err)?;
    Ok(config.sample_rate())
}

fn state_to_u8(s: PlayState) -> u8 {
    match s {
        PlayState::Stopped => 0,
        PlayState::Playing => 1,
        PlayState::Paused => 2,
    }
}

fn u8_to_state(v: u8) -> PlayState {
    match v {
        1 => PlayState::Playing,
        2 => PlayState::Paused,
        _ => PlayState::Stopped,
    }
}

fn check_rates(tracks: &[Arc<AudioBuffer>], rate: u32) -> Result<(), EngineError> {
    match tracks.iter().position(|t| t.sample_rate != rate) {
        Some(i) => Err(EngineError::Device(format!(
            "track {i} sample rate {} != device rate {rate}",
            tracks[i].sample_rate
        ))),
        None => Ok(()),
    }
}

/// Plays tracks on the default output device; controlled through a lock-free queue.
pub struct Engine {
    _stream: cpal::Stream,
    commands: Producer<Command>,
    position: Arc<AtomicU64>,
    state: Arc<AtomicU8>,
    sample_rate: u32,
    last_error: Arc<Mutex<Option<String>>>,
}

impl Engine {
    pub fn start(tracks: Vec<Arc<AudioBuffer>>) -> Result<Engine, EngineError> {
        let device = default_device()?;
        let supported = device.default_output_config().map_err(dev_err)?;
        if supported.sample_format() != SampleFormat::F32 {
            return Err(EngineError::Device(format!(
                "default output format is {}, only f32 is supported",
                supported.sample_format()
            )));
        }
        let sample_rate = supported.sample_rate();
        let channels = usize::from(supported.channels());
        if channels < 2 {
            return Err(EngineError::Device(
                "output has fewer than 2 channels".into(),
            ));
        }
        check_rates(&tracks, sample_rate)?;
        let max_block = MAX_BLOCK_CAP;

        let mut renderer = Renderer::new(tracks, sample_rate, max_block);
        let (producer, mut consumer) = RingBuffer::<Command>::new(QUEUE_LEN);
        let position = Arc::new(AtomicU64::new(0));
        let state = Arc::new(AtomicU8::new(state_to_u8(PlayState::Stopped)));
        let last_error = Arc::new(Mutex::new(None));
        let mut scratch = vec![0.0f32; 2 * max_block];

        let (pos_cb, state_cb, err_cb) = (position.clone(), state.clone(), last_error.clone());
        let stream = device
            .build_output_stream(
                supported.config(),
                move |data: &mut [f32], _: &OutputCallbackInfo| {
                    while let Ok(cmd) = consumer.pop() {
                        renderer.apply(cmd);
                    }
                    for chunk in data.chunks_mut(channels * max_block) {
                        let frames = chunk.len() / channels;
                        let stereo = &mut scratch[..2 * frames];
                        renderer.render(stereo);
                        for (out, src) in chunk
                            .chunks_exact_mut(channels)
                            .zip(stereo.as_chunks::<2>().0.iter())
                        {
                            // The stretcher can overshoot 1.0 slightly.
                            out[0] = src[0].clamp(-1.0, 1.0);
                            out[1] = src[1].clamp(-1.0, 1.0);
                            out[2..].fill(0.0);
                        }
                    }
                    pos_cb.store(renderer.position(), Ordering::Relaxed);
                    state_cb.store(state_to_u8(renderer.state()), Ordering::Relaxed);
                },
                move |e| {
                    if let Ok(mut slot) = err_cb.lock() {
                        *slot = Some(e.to_string());
                    }
                },
                None,
            )
            .map_err(dev_err)?;
        stream.play().map_err(dev_err)?;

        Ok(Engine {
            _stream: stream,
            commands: producer,
            position,
            state,
            sample_rate,
            last_error,
        })
    }

    pub fn send(&mut self, cmd: Command) -> Result<(), EngineError> {
        self.commands.push(cmd).map_err(|_| EngineError::QueueFull)
    }

    pub fn position(&self) -> u64 {
        self.position.load(Ordering::Relaxed)
    }

    pub fn state(&self) -> PlayState {
        u8_to_state(self.state.load(Ordering::Relaxed))
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|e| e.clone())
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn check_rates_rejects_mismatch() {
        let track = |sample_rate| {
            Arc::new(AudioBuffer {
                sample_rate,
                left: vec![],
                right: vec![],
            })
        };
        assert!(check_rates(&[track(48000), track(48000)], 48000).is_ok());
        let err = check_rates(&[track(48000), track(44100)], 48000).unwrap_err();
        assert!(err.to_string().contains("track 1"), "{err}");
    }

    #[test]
    #[ignore = "needs an audio device"]
    fn starts_and_reports_position() {
        let rate = default_output_sample_rate().unwrap();
        let silent = Arc::new(AudioBuffer {
            sample_rate: rate,
            left: vec![0.0; rate as usize],
            right: vec![0.0; rate as usize],
        });
        let mut engine = Engine::start(vec![silent]).unwrap();
        engine.send(Command::Play).unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(engine.position() > 0);
        assert_eq!(engine.state(), PlayState::Playing);
    }
}
