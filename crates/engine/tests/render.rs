use std::sync::Arc;

use mutor_engine::{AudioBuffer, Command, Direction, LoopRegion, Renderer};

const BLOCK: usize = 512;
/// 5 ms at 48 kHz.
const FADE: usize = 240;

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
    // Play ramps in over FADE frames; after that the output is the source, sample for sample.
    for i in FADE..BLOCK {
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
    assert_eq!(out[2 * FADE], src[999 - FADE]);
    assert_eq!(out[2 * (FADE + 1)], src[998 - FADE]);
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

// ---- declick and smoothness (plan 3a task 9) ----

fn sine(frames: usize, hz: f32) -> Vec<f32> {
    (0..frames)
        .map(|i| 0.5 * (i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin())
        .collect()
}

/// Renders `blocks` blocks of `block` frames and returns the left channel.
fn render_left(r: &mut Renderer, blocks: usize, block: usize) -> Vec<f32> {
    let mut out = vec![0.0; block * 2];
    let mut left = Vec::new();
    for _ in 0..blocks {
        r.render(&mut out);
        left.extend(out.chunks(2).map(|f| f[0]));
    }
    left
}

fn max_jump(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// A 440 Hz amplitude-0.5 sine steps at most 0.5 * 2 * pi * 440 / 48000 = 0.0288 per sample.
/// The 5 ms ramp adds at most 0.5 / 240 = 0.0021, so 0.035 leaves a little float margin
/// and is still 28x below the ~1.0 step of an undeclicked cut.
const SINE_JUMP_BOUND: f32 = 0.035;

#[test]
fn entering_loop_from_outside_has_no_fade_dip() {
    let mut r = renderer(vec![track(vec![1.0; 48_000])]);
    r.apply(Command::SetLoop(Some(LoopRegion {
        start: 10_000,
        end: 20_000,
    })));
    r.apply(Command::Seek(9_000));
    r.apply(Command::Play);
    let left = render_left(&mut r, 4, BLOCK); // frames 9000..11048 cross the loop start
    assert!(left[FADE..].iter().all(|&s| (s - 1.0).abs() < 1e-5));
}

#[test]
fn loop_leading_edge_fades_after_a_wrap() {
    let mut r = renderer(vec![track(vec![1.0; 10_000])]);
    r.apply(Command::SetLoop(Some(LoopRegion {
        start: 1_000,
        end: 3_000,
    })));
    r.apply(Command::Seek(2_500));
    r.apply(Command::Play);
    let left = render_left(&mut r, 2, BLOCK); // wrap at output frame 500
    assert!(left[499] < 0.01, "trailing edge fades: {}", left[499]);
    assert_eq!(left[500], 0.0);
    assert!((left[500 + FADE / 2] - 0.5).abs() < 0.02);
    assert!((left[500 + FADE] - 1.0).abs() < 1e-5);
}

#[test]
fn pause_ramps_to_zero_within_5ms() {
    let mut r = renderer(vec![track(vec![1.0; 48_000])]);
    r.apply(Command::Play);
    render_left(&mut r, 2, BLOCK);
    r.apply(Command::Pause);
    let left = render_left(&mut r, 1, BLOCK);
    assert!((left[0] - 1.0).abs() < 0.01, "ramp starts at full level");
    assert!((left[FADE / 2] - 0.5).abs() < 0.02, "linear over ~5 ms");
    assert!(left[FADE..].iter().all(|&s| s == 0.0), "silent after 5 ms");
    // 1/240 = 0.0042 per frame; an undeclicked pause steps by 1.0.
    assert!(max_jump(&left) < 0.005, "{}", max_jump(&left));
}

#[test]
fn stop_ramps_then_rewinds() {
    let mut r = renderer(vec![track(sine(48_000, 440.0))]);
    r.apply(Command::Play);
    let mut left = render_left(&mut r, 2, BLOCK);
    r.apply(Command::Stop);
    left.extend(render_left(&mut r, 1, BLOCK));
    assert!(max_jump(&left) < SINE_JUMP_BOUND, "{}", max_jump(&left));
    assert_eq!(r.position(), 0);
    assert_eq!(r.state(), mutor_engine::PlayState::Stopped);
}

#[test]
fn seek_has_no_step_discontinuity() {
    // Seeking 1000 frames (not a whole number of periods) would step by up to 1.0 if cut.
    let mut r = renderer(vec![track(sine(48_000, 440.0))]);
    r.apply(Command::Play);
    let mut left = render_left(&mut r, 2, BLOCK);
    r.apply(Command::Seek(10_007));
    left.extend(render_left(&mut r, 2, BLOCK));
    assert!(max_jump(&left) < SINE_JUMP_BOUND, "{}", max_jump(&left));
    assert!(r.position() > 10_007);
}

#[test]
fn speed_change_produces_no_silence_gap() {
    let mut r = renderer(vec![track(sine(96_000, 440.0))]);
    r.apply(Command::SetSpeed(0.75));
    r.apply(Command::Play);
    let mut left = render_left(&mut r, 20, BLOCK);
    let before = left.len();
    r.apply(Command::SetSpeed(0.8));
    left.extend(render_left(&mut r, 20, BLOCK));
    for w in left[before..].as_chunks::<480>().0 {
        let rms = (w.iter().map(|s| s * s).sum::<f32>() / w.len() as f32).sqrt();
        assert!(rms > 0.1, "10 ms window is near-silent, rms {rms}");
    }
    assert!(
        max_jump(&left[before..]) < 0.1,
        "{}",
        max_jump(&left[before..])
    );
}

/// At 0.75x the stretcher's own output steps by a little more than the source's 0.029
/// (measured steady state: see `slow_speed_baseline_step`); 0.06 is about 2x that, still 5x
/// below the 0.2-0.67 steps of an undeclicked command.
const SLOW_JUMP_BOUND: f32 = 0.06;

/// Runs `command` at 0.75x on a 440 Hz sine, for 8 different phases of the sine and of the
/// command timing, and returns each run's left channel from 2 blocks before the command.
fn slow_runs(
    setup: impl Fn(&mut Renderer, usize),
    command: impl Fn(&mut Renderer, usize),
) -> Vec<Vec<f32>> {
    (0..8)
        .map(|k| {
            let mut r = renderer(vec![track(sine(96_000, 440.0))]);
            r.apply(Command::SetSpeed(0.75));
            r.apply(Command::Play);
            render_left(&mut r, 20, BLOCK);
            render_left(&mut r, 1, 14 * k + 1); // moves the command's phase
            setup(&mut r, k);
            let mut left = render_left(&mut r, 2, BLOCK);
            command(&mut r, k);
            left.extend(render_left(&mut r, 8, BLOCK));
            left
        })
        .collect()
}

fn assert_all_smooth(runs: &[Vec<f32>]) {
    for (k, left) in runs.iter().enumerate() {
        assert!(
            max_jump(left) < SLOW_JUMP_BOUND,
            "phase {k}: max step {}",
            max_jump(left)
        );
    }
}

#[test]
fn slow_speed_baseline_step() {
    let runs = slow_runs(|_, _| {}, |_, _| {});
    for left in &runs {
        assert!(max_jump(left) < 0.04, "{}", max_jump(left));
    }
}

#[test]
fn seek_at_slow_speed_is_smooth() {
    assert_all_smooth(&slow_runs(
        |_, _| {},
        |r, k| r.apply(Command::Seek(40_000 + 14 * k as u64)),
    ));
}

#[test]
fn seek_at_slow_speed_has_no_silence_gap() {
    let mut r = renderer(vec![track(sine(96_000, 440.0))]);
    r.apply(Command::SetSpeed(0.75));
    r.apply(Command::Play);
    render_left(&mut r, 20, BLOCK);
    r.apply(Command::Seek(40_000));
    let left = render_left(&mut r, 10, BLOCK);
    // After the declick (5 ms down, 5 ms up) every 10 ms window carries the tone again.
    for w in left[1440..].as_chunks::<480>().0 {
        let rms = (w.iter().map(|s| s * s).sum::<f32>() / w.len() as f32).sqrt();
        assert!(rms > 0.1, "10 ms window is near-silent, rms {rms}");
    }
}

#[test]
fn pause_at_slow_speed_is_smooth() {
    assert_all_smooth(&slow_runs(|_, _| {}, |r, _| r.apply(Command::Pause)));
}

#[test]
fn play_after_pause_at_slow_speed_is_smooth() {
    assert_all_smooth(&slow_runs(
        |r, _| {
            r.apply(Command::Pause);
        },
        |r, _| r.apply(Command::Play),
    ));
}

#[test]
fn direction_change_at_slow_speed_is_smooth() {
    assert_all_smooth(&slow_runs(
        |_, _| {},
        |r, _| r.apply(Command::SetDirection(Direction::Reverse)),
    ));
}

#[test]
fn speed_to_one_is_smooth() {
    assert_all_smooth(&slow_runs(
        |_, _| {},
        |r, _| r.apply(Command::SetSpeed(1.0)),
    ));
}

#[test]
fn speed_from_one_is_smooth() {
    let runs: Vec<Vec<f32>> = (0..8)
        .map(|k| {
            let mut r = renderer(vec![track(sine(96_000, 440.0))]);
            r.apply(Command::Play);
            render_left(&mut r, 20, BLOCK);
            render_left(&mut r, 1, 14 * k + 1);
            let mut left = render_left(&mut r, 2, BLOCK);
            r.apply(Command::SetSpeed(0.75));
            left.extend(render_left(&mut r, 8, BLOCK));
            left
        })
        .collect();
    assert_all_smooth(&runs);
}

#[test]
fn stop_keeps_a_queued_speed_change() {
    let mut r = renderer(vec![track(sine(96_000, 440.0))]);
    r.apply(Command::SetSpeed(0.75));
    r.apply(Command::Play);
    render_left(&mut r, 4, BLOCK);
    r.apply(Command::SetSpeed(1.0));
    r.apply(Command::Stop);
    render_left(&mut r, 2, BLOCK);
    assert_eq!(r.speed(), 1.0);
    assert_eq!(r.position(), 0);
}

#[test]
fn play_during_stop_fade_rewinds_and_plays() {
    let mut r = renderer(vec![track(sine(96_000, 440.0))]);
    r.apply(Command::Play);
    render_left(&mut r, 2, BLOCK);
    r.apply(Command::Stop);
    r.apply(Command::Play);
    let left = render_left(&mut r, 4, BLOCK);
    assert_eq!(r.state(), mutor_engine::PlayState::Playing);
    assert!(r.position() < 2048, "not rewound: {}", r.position());
    assert!(left[1500..].iter().any(|s| s.abs() > 0.3), "playing again");
    assert!(max_jump(&left) < SINE_JUMP_BOUND, "{}", max_jump(&left));
}

#[test]
fn pause_then_seek_in_one_fade_is_smooth() {
    let mut r = renderer(vec![track(sine(96_000, 440.0))]);
    r.apply(Command::Play);
    let mut left = render_left(&mut r, 2, BLOCK);
    r.apply(Command::Pause);
    r.apply(Command::Seek(10_007));
    left.extend(render_left(&mut r, 2, BLOCK));
    assert!(max_jump(&left) < SINE_JUMP_BOUND, "{}", max_jump(&left));
    assert_eq!(r.position(), 10_007);
    assert_eq!(r.state(), mutor_engine::PlayState::Paused);
}

#[test]
fn seek_then_pause_in_one_fade_is_smooth() {
    let mut r = renderer(vec![track(sine(96_000, 440.0))]);
    r.apply(Command::Play);
    let mut left = render_left(&mut r, 2, BLOCK);
    r.apply(Command::Seek(10_007));
    r.apply(Command::Pause);
    left.extend(render_left(&mut r, 2, BLOCK));
    assert!(max_jump(&left) < SINE_JUMP_BOUND, "{}", max_jump(&left));
    assert_eq!(r.position(), 10_007);
    assert_eq!(r.state(), mutor_engine::PlayState::Paused);
}

#[test]
fn pause_twice_in_one_fade_is_smooth() {
    let mut r = renderer(vec![track(sine(96_000, 440.0))]);
    r.apply(Command::Play);
    let mut left = render_left(&mut r, 2, BLOCK);
    r.apply(Command::Pause);
    r.apply(Command::Pause);
    left.extend(render_left(&mut r, 2, BLOCK));
    assert!(max_jump(&left) < SINE_JUMP_BOUND, "{}", max_jump(&left));
}

#[test]
fn gain_ramp_spans_5ms_across_small_blocks() {
    let mut r = renderer(vec![track(vec![1.0; 48_000])]);
    r.apply(Command::Play);
    render_left(&mut r, 8, 64);
    r.apply(Command::SetGain(0, 0.0));
    let left = render_left(&mut r, 6, 64); // 384 frames in 64-frame blocks
    assert!((left[0] - 1.0).abs() < 0.01);
    assert!((left[120] - 0.5).abs() < 0.02, "{}", left[120]);
    assert!(left[FADE + 2] < 1e-5);
    assert!(max_jump(&left) < 0.005, "{}", max_jump(&left));
}
