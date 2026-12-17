use crate::AudioBuffer;
use rubato::audioadapter_buffers::direct::SequentialSliceOfVecs;
use rubato::{Fft, FixedSync, Resampler};
use std::fs::File;
use std::path::Path;
use symphonia::core::errors::Error;
use symphonia::core::formats::TrackType;
use symphonia::core::formats::probe::Hint;
use symphonia::core::io::MediaSourceStream;

/// Errors raised while decoding an audio file.
#[derive(thiserror::Error, Debug)]
pub enum DecodeError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("unsupported format: {0}")]
    Unsupported(String),
    #[error("corrupt audio: {0}")]
    Corrupt(String),
}

/// Decodes an audio file to stereo f32 at `target_rate`.
/// Mono is duplicated to both channels; extra channels beyond two are dropped.
pub fn decode_file(path: &Path, target_rate: u32) -> Result<AudioBuffer, DecodeError> {
    let file = File::open(path)?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let mut format = symphonia::default::get_probe()
        .probe(&hint, stream, Default::default(), Default::default())
        .map_err(|e| DecodeError::Unsupported(e.to_string()))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or_else(|| DecodeError::Unsupported("no audio track".into()))?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or_else(|| DecodeError::Unsupported("no audio codec parameters".into()))?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &Default::default())
        .map_err(|e| DecodeError::Unsupported(e.to_string()))?;

    let mut out = AudioBuffer {
        sample_rate: target_rate,
        left: Vec::new(),
        right: Vec::new(),
    };
    let mut source_rate = target_rate;
    let mut planes: Vec<Vec<f32>> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(p)) => p,
            Ok(None) => break,
            // Truncated stream: keep the audio decoded so far.
            Err(Error::IoError(_)) if !out.left.is_empty() => break,
            Err(e) => return Err(DecodeError::Corrupt(e.to_string())),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A bad single packet is skipped (common at mp3 ends).
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(e) => return Err(DecodeError::Corrupt(e.to_string())),
        };
        source_rate = decoded.spec().rate();
        decoded.copy_to_vecs_planar(&mut planes);
        let Some(first) = planes.first() else {
            continue;
        };
        out.left.extend_from_slice(first);
        out.right.extend_from_slice(planes.get(1).unwrap_or(first));
    }
    if out.left.is_empty() {
        return Err(DecodeError::Corrupt("no audio decoded".into()));
    }
    if source_rate != target_rate {
        resample(&mut out, source_rate)?;
    }
    Ok(out)
}

/// Resamples both channels of `buf` in place from `source_rate` to `buf.sample_rate`.
fn resample(buf: &mut AudioBuffer, source_rate: u32) -> Result<(), DecodeError> {
    let corrupt = |e: &dyn std::fmt::Display| DecodeError::Corrupt(format!("resample: {e}"));
    let frames = buf.left.len();
    let mut resampler = Fft::<f32>::new(
        source_rate as usize,
        buf.sample_rate as usize,
        1024,
        2,
        FixedSync::Input,
    )
    .map_err(|e| corrupt(&e))?;
    let input = [
        std::mem::take(&mut buf.left),
        std::mem::take(&mut buf.right),
    ];
    let capacity = resampler.process_all_needed_output_len(frames);
    let mut output = [vec![0.0_f32; capacity], vec![0.0_f32; capacity]];
    let (_, produced) = resampler
        .process_all_into_buffer(
            &SequentialSliceOfVecs::new(&input[..], 2, frames).map_err(|e| corrupt(&e))?,
            &mut SequentialSliceOfVecs::new_mut(&mut output[..], 2, capacity)
                .map_err(|e| corrupt(&e))?,
            frames,
            None,
        )
        .map_err(|e| corrupt(&e))?;
    // Trim to the exact scaled length so duration is preserved.
    let wanted = (frames as f64 * buf.sample_rate as f64 / source_rate as f64).round() as usize;
    let [mut left, mut right] = output;
    left.truncate(produced.min(wanted));
    right.truncate(produced.min(wanted));
    (buf.left, buf.right) = (left, right);
    Ok(())
}
