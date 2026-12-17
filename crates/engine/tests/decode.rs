mod fixtures;

use mutor_engine::{DecodeError, decode_file};
use std::path::Path;

#[test]
fn decodes_mono_wav_to_stereo() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mono.wav");
    fixtures::write_sine(&path, 440.0, 1.0, 48_000, 1);
    let b = decode_file(&path, 48_000).unwrap();
    assert_eq!(b.frames(), 48_000);
    assert_eq!(b.sample_rate, 48_000);
    assert_eq!(b.left, b.right);
    let peak = b.left.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    assert!((0.45..=0.55).contains(&peak), "peak {peak}");
}

#[test]
fn decodes_stereo_wav() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("stereo.wav");
    fixtures::write_sine(&path, 440.0, 0.5, 48_000, 2);
    assert_eq!(decode_file(&path, 48_000).unwrap().frames(), 24_000);
}

#[test]
fn missing_file_is_io_error() {
    assert!(matches!(
        decode_file(Path::new("does-not-exist.wav"), 48_000),
        Err(DecodeError::Io(_))
    ));
}

#[test]
fn garbage_file_is_unsupported() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.wav");
    std::fs::write(&path, b"not audio at all").unwrap();
    assert!(matches!(
        decode_file(&path, 48_000),
        Err(DecodeError::Unsupported(_) | DecodeError::Corrupt(_))
    ));
}
