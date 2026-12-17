mod fixtures;

use mutor_engine::AudioBuffer;

#[test]
fn frames_counts_left_channel() {
    let b = AudioBuffer {
        sample_rate: 48_000,
        left: vec![0.0; 10],
        right: vec![0.0; 10],
    };
    assert_eq!(b.frames(), 10);
}

#[test]
fn write_sine_creates_readable_wav() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sine.wav");
    fixtures::write_sine(&path, 440.0, 0.5, 44_100, 1);
    let reader = hound::WavReader::open(&path).unwrap();
    let spec = reader.spec();
    assert_eq!(spec.channels, 1);
    assert_eq!(spec.sample_rate, 44_100);
    assert_eq!(reader.len(), 22_050);
}
