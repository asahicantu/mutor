use std::sync::Arc;

use mutor_engine::{AudioBuffer, Command, Direction, LoopRegion, Renderer};

const BLOCK: usize = 512;

fn track(samples: Vec<f32>) -> Arc<AudioBuffer> {
    Arc::new(AudioBuffer {
        sample_rate: 48_000,
        left: samples.clone(),
        right: samples,
    })
}

fn renderer(tracks: Vec<Arc<AudioBuffer>>) -> Renderer {
    Renderer::new(tracks, 48_000, BLOCK)
}

#[test]
fn silent_when_stopped() {
    let mut r = renderer(vec![track(vec![1.0; 2000])]);
    let mut out = [1.0; BLOCK * 2];
    r.render(&mut out);
    assert!(out.iter().all(|&s| s == 0.0));
}

#[test]
fn speed_one_is_sample_exact() {
    let src: Vec<f32> = (0..2000).map(|i| i as f32 / 100_000.0).collect();
    let mut r = renderer(vec![track(src.clone())]);
    r.apply(Command::Play);
    let mut out = [0.0; BLOCK * 2];
    r.render(&mut out);
    for i in 0..BLOCK {
        assert_eq!(out[2 * i], src[i]);
        assert_eq!(out[2 * i + 1], src[i]);
    }
}

#[test]
fn reverse_renders_backwards() {
    let src: Vec<f32> = (0..2000).map(|i| i as f32 / 100_000.0).collect();
    let mut r = renderer(vec![track(src.clone())]);
    r.apply(Command::Seek(1000));
    r.apply(Command::SetDirection(Direction::Reverse));
    r.apply(Command::Play);
    let mut out = [0.0; BLOCK * 2];
    r.render(&mut out);
    assert_eq!(out[0], src[999]);
    assert_eq!(out[2], src[998]);
}

#[test]
fn mute_command_reaches_mixer() {
    let mut r = renderer(vec![track(vec![0.1; 4000]), track(vec![0.2; 4000])]);
    r.apply(Command::SetMute(0, true));
    r.apply(Command::Play);
    let mut out = [0.0; BLOCK * 2];
    r.render(&mut out);
    r.render(&mut out);
    assert!(out.iter().all(|&s| (s - 0.2).abs() < 1e-5));
}

#[test]
fn invalid_loop_is_ignored() {
    let mut r = renderer(vec![track(vec![0.0; 2000])]);
    r.apply(Command::SetLoop(Some(LoopRegion { start: 5, end: 5 })));
    assert_eq!(r.loop_region(), None);
}

#[test]
fn loop_edges_are_faded() {
    let mut r = renderer(vec![track(vec![1.0; 48_000])]);
    r.apply(Command::SetLoop(Some(LoopRegion {
        start: 0,
        end: 48_000,
    })));
    r.apply(Command::Play);
    let mut out = [0.0; BLOCK * 2];
    r.render(&mut out);
    assert_eq!(out[0], 0.0);
    assert!((out[2 * 240] - 1.0).abs() < 1e-5);
}

#[test]
fn speed_is_stored_clamped() {
    let mut r = renderer(vec![track(vec![0.0; 10])]);
    r.apply(Command::SetSpeed(4.0));
    assert_eq!(r.speed(), 1.5);
    r.apply(Command::SetSpeed(0.0));
    assert_eq!(r.speed(), 0.25);
}

#[test]
fn speed_half_consumes_half_frames() {
    let mut r = renderer(vec![track(vec![0.0; 10_000])]);
    r.apply(Command::SetSpeed(0.5));
    r.apply(Command::Play);
    let mut out = [0.0; BLOCK * 2];
    for _ in 0..10 {
        r.render(&mut out);
    }
    assert!(r.position().abs_diff(2560) <= 1, "{}", r.position());
}

#[test]
fn speed_is_clamped_when_rendering() {
    for (req, expect) in [(4.0, 768u64), (0.0, 128)] {
        let mut r = renderer(vec![track(vec![0.0; 10_000])]);
        r.apply(Command::SetSpeed(req));
        r.apply(Command::Play);
        let mut out = [0.0; BLOCK * 2];
        r.render(&mut out);
        assert!(r.position().abs_diff(expect) <= 1, "{}", r.position());
    }
}

#[test]
fn stretched_output_is_finite() {
    let sine: Vec<f32> = (0..96_000)
        .map(|i| 0.5 * (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin())
        .collect();
    let mut r = renderer(vec![track(sine)]);
    r.apply(Command::SetSpeed(0.75));
    r.apply(Command::Play);
    let mut out = [0.0; BLOCK * 2];
    let (mut sum_sq, mut n) = (0.0f32, 0usize);
    for i in 0..50 {
        r.render(&mut out);
        let p = out.iter().fold(0f32, |a, s| a.max(s.abs()));
        assert!(p.is_finite() && p <= 1.0, "{p}");
        if i >= 20 {
            sum_sq += out.iter().map(|s| s * s).sum::<f32>();
            n += out.len();
        }
    }
    let rms = (sum_sq / n as f32).sqrt();
    assert!(rms > 0.1, "output is silent, rms {rms}");
}

#[test]
fn tiny_block_at_slow_speed_is_silent_and_safe() {
    let mut r = renderer(vec![track(vec![1.0; 1000])]);
    r.apply(Command::SetSpeed(0.25));
    r.apply(Command::Play);
    let mut out = [1.0f32; 2];
    r.render(&mut out);
    assert_eq!(out, [0.0, 0.0]);
}
