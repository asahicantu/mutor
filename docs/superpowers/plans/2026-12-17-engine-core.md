# Engine Core Implementation Plan (plan 1 of 4)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust crate `mutor-engine` that decodes audio files and plays several tracks together through the default Windows output, with play/pause/stop/seek, loop, reverse, speed without pitch change and per-track gain/mute/solo, plus a `task engine:play` command to hear it.

**Architecture:** Pure, device-free logic (`Transport`, `Mixer`, `Renderer`) does all the work and is unit-tested offline. A thin `Engine` wraps a cpal output stream: the audio callback only calls `Renderer::render`, and receives `Command`s through a lock-free `rtrb` queue. The playback position goes back through an atomic.

**Tech Stack:** Rust 1.99 (edition 2024), cpal 0.18 (WASAPI), symphonia 0.6, rubato 5, signalsmith-stretch 0.1, rtrb 0.4, thiserror 2, hound 3.5 (tests and example), go-task 3.54.

**Spec:** `docs/superpowers/specs/2026-12-17-mutor-practice-studio-design.md` (§5.2 is this plan; the rest is context.)

**Later plans:** 2 = analysis worker, 3 = Tauri app + studio UI + sessions, 4 = recording, sound check and monitoring. This plan has no input/recording code.

## Global Constraints

- License: dependencies must be Apache-compatible (MIT, Apache, BSD, MPL). No GPL. (Every crate above qualifies.)
- Real-time rule: no allocation, locks, I/O or logging in the audio callback or anything it calls (`Renderer::render` and below). Every buffer is allocated before the stream starts.
- Speed range is clamped to **0.25×–1.5×**. At exactly 1.0× the stretcher is bypassed, so output is sample-exact.
- Supported inputs: mp3, wav, ogg/vorbis, flac, aac/m4a.
- Internal format: 32-bit float, **stereo**, at the output device's sample rate (mono sources are duplicated to both channels).
- Positions are in frames (`u64`) of the device-rate buffers.
- Every project command is a task in `Taskfile.yml` and listed in `README.md`'s "Commands" table, added in the same task that introduces it.
- Commits: Conventional Commits, straight to `main`, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **Muting/soloing or changing gain while playing must not click.** Gain changes ramp linearly across one render block. Test in Task 3 (`gain_change_ramps_over_one_block`).
2. **Loop wrap must not click.** A short fade-out before the loop end and fade-in after the loop start (`LOOP_FADE_MS = 5`). Test in Task 2 (`loop_edge_gain_*`).
3. **A file at a different sample rate (44.1 kHz song, 48 kHz device) must play at the correct pitch and length.** Resample on decode. Test in Task 1 (`decodes_and_resamples_to_target_rate`).
4. **Seeking past the end, or a loop region outside the song, must not panic or play garbage.** Clamp both. Tests in Task 2 (`seek_clamps_to_length`, `set_loop_clamps_and_rejects_empty`).
5. **Tracks of slightly different lengths** (stems often differ by a few frames) must not read out of bounds. Mixer treats missing frames as silence. Test in Task 3 (`shorter_track_reads_as_silence`).

---

## File structure

```
Cargo.toml                      workspace (members: crates/engine)
Taskfile.yml                    project commands
README.md                       + "Commands" table
.gitignore                      + /target
crates/engine/Cargo.toml
crates/engine/src/lib.rs        module list + public re-exports
crates/engine/src/buffer.rs     AudioBuffer (stereo f32 at a sample rate)
crates/engine/src/decode.rs     decode_file(): symphonia + rubato → AudioBuffer
crates/engine/src/transport.rs  Transport state machine (position, loop, reverse), loop_edge_gain()
crates/engine/src/mixer.rs      Mixer: per-track gain/mute/solo with ramps, mixes one frame range
crates/engine/src/stretch.rs    Stretcher: wraps signalsmith-stretch, bypass at 1.0×
crates/engine/src/command.rs    Command enum, PlayState, Direction, LoopRegion, TrackId
crates/engine/src/renderer.rs   Renderer: applies Commands, renders interleaved stereo blocks
crates/engine/src/device.rs     Engine: cpal output stream + rtrb queue + atomic position
crates/engine/examples/play.rs  CLI to hear the engine
crates/engine/tests/fixtures.rs helper: write sine WAVs with hound into a temp dir
```

---

### Task 1: Workspace, task runner, decoder

**Files:**
- Create: `Cargo.toml`, `Taskfile.yml`, `crates/engine/Cargo.toml`, `crates/engine/src/lib.rs`, `crates/engine/src/buffer.rs`, `crates/engine/src/decode.rs`, `crates/engine/tests/fixtures.rs`, `crates/engine/tests/decode.rs`
- Modify: `README.md`, `.gitignore`

**Interfaces:**
- Produces:
  - `pub struct AudioBuffer { pub sample_rate: u32, pub left: Vec<f32>, pub right: Vec<f32> }` with `pub fn frames(&self) -> u64`
  - `pub fn decode_file(path: &Path, target_rate: u32) -> Result<AudioBuffer, DecodeError>`
  - `#[derive(thiserror::Error, Debug)] pub enum DecodeError { Io(std::io::Error), Unsupported(String), Corrupt(String) }`
  - test helper `fixtures::write_sine(path: &Path, freq_hz: f32, secs: f32, rate: u32, channels: u16)`

- [ ] **Step 1: Scaffold.** Root `Cargo.toml` is a workspace with `resolver = "3"` and `members = ["crates/engine"]`. Engine crate `mutor-engine`, edition 2024, license `Apache-2.0`. symphonia with features `["mp3", "aac", "isomp4"]` on top of the defaults (defaults already include wav, flac, ogg, vorbis). Add `/target` to `.gitignore`.

- [ ] **Step 2: Taskfile + README.** `Taskfile.yml` (`version: '3'`) with these tasks:

| task | command |
|---|---|
| `test` | `cargo test --workspace` |
| `lint` | `cargo clippy --workspace --all-targets -- -D warnings` |
| `fmt` | `cargo fmt --all` |
| `fmt:check` | `cargo fmt --all -- --check` |
| `check` | runs `fmt:check`, `lint`, `test` in that order |

Add a `## Commands` section to `README.md` with a table (task, what it does), plus one line at the top of the section: "Requires Rust (MSVC toolchain) and [Task](https://taskfile.dev). Run `task --list` to see all tasks."

- [ ] **Step 3: Write failing tests** in `crates/engine/tests/decode.rs`:

```rust
#[test] fn decodes_and_resamples_to_target_rate() {
    // 1.0 s, 440 Hz, mono, 44_100 Hz → decode at 48_000
    let buf = decode_file(&wav, 48_000).unwrap();
    assert_eq!(buf.sample_rate, 48_000);
    assert!((buf.frames() as i64 - 48_000).abs() <= 64);
    assert_eq!(buf.left, buf.right);              // mono duplicated
    let peak = buf.left.iter().fold(0f32, |m, s| m.max(s.abs()));
    assert!((peak - 0.5).abs() < 0.05);            // fixture amplitude 0.5
}
#[test] fn decodes_stereo_at_same_rate_without_resampling() { /* 48k stereo → 48k: frames == 48_000 exactly */ }
#[test] fn missing_file_is_io_error()   { assert!(matches!(decode_file(Path::new("nope.wav"), 48_000), Err(DecodeError::Io(_)))); }
#[test] fn garbage_file_is_unsupported() { /* write b"not audio" to x.wav → Err(Unsupported(_) | Corrupt(_)) */ }
```

- [ ] **Step 4: Run** `task test`. Expected: FAIL (decode_file not defined).

- [ ] **Step 5: Implement `decode_file`** in `decode.rs`. Probe by extension hint, decode every packet to f32, then fold to stereo (mono → duplicate, >2 channels → keep first two). If `source_rate != target_rate`, resample both channels with rubato's FFT fixed-input resampler, and flush the tail so the length is preserved. A decode error on a single packet is skipped (common at mp3 ends). Failing to probe the file at all is `Unsupported`.

- [ ] **Step 6: Run** `task check`. Expected: fmt, clippy and all 4 tests pass.

- [ ] **Step 7: Commit** `feat(engine): workspace, task runner and audio decoder`.

---

### Task 2: Transport (position, loop, reverse)

**Files:**
- Create: `crates/engine/src/command.rs`, `crates/engine/src/transport.rs` (unit tests in-file `#[cfg(test)]`)

**Interfaces:**
- Produces (in `command.rs`):
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum PlayState { Stopped, Playing, Paused }`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Direction { Forward, Reverse }`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct LoopRegion { pub start: u64, pub end: u64 }` (end exclusive)
  - `pub type TrackId = usize;`
- Produces (in `transport.rs`):
  - `Transport::new(length: u64) -> Self` (Stopped, position 0, Forward, no loop)
  - `play(&mut self)`, `pause(&mut self)`, `stop(&mut self)` (Stopped and position → loop start if a loop is set, else 0)
  - `seek(&mut self, frame: u64)` clamps to `length`
  - `set_direction(&mut self, d: Direction)`
  - `set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), LoopError>`: clamps `end` to `length`. `Err(LoopError::Empty)` if `start >= end` after clamping.
  - `next_frame(&mut self) -> Option<u64>`: if Playing, returns the frame to read now and advances one frame in the current direction. Otherwise `None`.
  - `position(&self) -> u64`, `state(&self) -> PlayState`, `loop_region(&self) -> Option<LoopRegion>`, `direction(&self) -> Direction`
  - `pub const LOOP_FADE_MS: u32 = 5;`
  - `pub fn loop_edge_gain(frame: u64, region: LoopRegion, fade_frames: u64) -> f32`

Rules `next_frame` must follow:
- **Forward:** after reading frame `p`, the position becomes `p+1`. If a loop is set and the position was inside the loop and now equals `loop.end`, it wraps to `loop.start`. Reaching `length` without a loop sets Stopped with position 0.
- **Reverse:** reads `p-1`, then the position becomes `p-1`. If a loop is set and the position reaches `loop.start` from inside the loop, it wraps to `loop.end`. Reaching 0 without a loop sets Stopped with position 0.
- A position outside the loop (after a seek) plays normally and only wraps once it has entered the loop.
- `loop_edge_gain` ramps linearly from 0 at the region edges to 1 at `fade_frames` inside them. It is 1.0 outside the region and when `fade_frames == 0`. A region shorter than `2*fade_frames` uses `len/2` as the fade.

- [ ] **Step 1: Write failing tests** (in `transport.rs`, length 100 unless noted):

```rust
#[test] fn stopped_yields_nothing()            { assert_eq!(Transport::new(100).next_frame(), None); }
#[test] fn forward_reads_consecutive_frames()  { /* play; next_frame ×3 == Some(0),Some(1),Some(2); position()==3 */ }
#[test] fn forward_end_without_loop_stops()    { /* seek(99); play; Some(99); then None; state()==Stopped; position()==0 */ }
#[test] fn forward_loop_wraps()                { /* loop 10..20, seek(18), play: 18,19,10,11 */ }
#[test] fn reverse_reads_backwards()           { /* seek(5), Reverse, play: 4,3,2 */ }
#[test] fn reverse_loop_wraps()                { /* loop 10..20, seek(11), Reverse, play: 10,19,18 */ }
#[test] fn reverse_at_zero_stops()             { /* seek(1), Reverse, play: Some(0), then None, Stopped */ }
#[test] fn seek_outside_loop_plays_until_entering() { /* loop 10..20, seek(30), play: 30,31,… reaches 99 then stops (never wraps) */ }
#[test] fn seek_clamps_to_length()             { /* seek(1_000) → position()==100 */ }
#[test] fn set_loop_clamps_and_rejects_empty() { /* Some(90..500) → Ok, region()==90..100; Some(100..500) → Err(Empty); Some(5..5) → Err(Empty) */ }
#[test] fn stop_returns_to_loop_start()        { /* loop 10..20, seek(15), play, stop → position()==10 */ }
#[test] fn pause_keeps_position()              { /* play, next×3, pause → position()==3, next_frame()==None */ }
#[test] fn loop_edge_gain_fades_at_edges()     { /* region 100..200, fade 10: f(100)==0.0, f(105)==0.5, f(110)==1.0, f(195)==0.5, f(150)==1.0 */ }
#[test] fn loop_edge_gain_short_region()       { /* region 100..110, fade 10 → f(105)==1.0, f(100)==0.0 */ }
#[test] fn loop_edge_gain_outside_region_is_one() { /* f(50)==1.0 */ }
```

- [ ] **Step 2: Run** `task test`. Expected: FAIL to compile.
- [ ] **Step 3: Implement** `command.rs` types and `transport.rs` to the rules above.
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): transport with loop and reverse`.

---

### Task 3: Mixer (gain, mute, solo, ramps)

**Files:**
- Create: `crates/engine/src/mixer.rs` (unit tests in-file)

**Interfaces:**
- Consumes: `AudioBuffer`, `TrackId`
- Produces:
  - `Mixer::new(tracks: Vec<Arc<AudioBuffer>>) -> Self` (every gain 1.0, unmuted, unsoloed)
  - `set_gain(&mut self, id: TrackId, gain: f32)` (clamped 0.0..=2.0), `set_mute(&mut self, id, bool)`, `set_solo(&mut self, id, bool)`. An unknown id is ignored.
  - `begin_block(&mut self, frames: usize)`: snapshots each track's current and target effective gain for a ramp over `frames`
  - `frame(&self, index_in_block: usize, source_frame: u64) -> (f32, f32)`: the mixed stereo sample for one source frame, using the ramped gain at that point in the block
  - `fn effective_gain(gain: f32, muted: bool, soloed: bool, any_solo: bool) -> f32` (private, tested): 0 if muted. If `any_solo`, 0 unless soloed. Otherwise `gain`.
  - `length(&self) -> u64`: the longest track's frame count

Mute wins over solo (a muted+soloed track is silent). A source frame past a track's end reads as 0.0.

- [ ] **Step 1: Write failing tests** (tracks: constant-value buffers, e.g. track 0 all 0.1, track 1 all 0.2):

```rust
#[test] fn mixes_tracks_by_sum()                 { /* begin_block(4); frame(0,0) == (0.3,0.3) */ }
#[test] fn mute_silences_track()                 { /* set_mute(1,true); two blocks; second block frame == (0.1,0.1) */ }
#[test] fn solo_plays_only_soloed_tracks()       { /* set_solo(1,true) → (0.2,0.2) after ramp */ }
#[test] fn mute_beats_solo()                     { /* solo 1 + mute 1 → (0.0,0.0) */ }
#[test] fn gain_change_ramps_over_one_block()    { /* single track 1.0; set_gain(0,0.0); begin_block(100): frame(0,_)≈1.0, frame(50,_)≈0.5, frame(99,_)≈0.01; next block all 0.0 */ }
#[test] fn shorter_track_reads_as_silence()      { /* track0 len 10, track1 len 5: frame(_,7) == (0.1,0.1); length()==10 */ }
#[test] fn unknown_track_id_is_ignored()         { /* set_gain(99, 0.0) no panic, output unchanged */ }
```

- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement `mixer.rs`.** Keep per-track `current_gain` and `target_gain` (f32). `begin_block` moves the previous target into current and computes the new target. The ramp is linear from current to target across `frames`. No allocation after `new`.
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): mixer with gain, mute, solo and click-free ramps`.

---

### Task 4: Renderer with speed (time-stretch)

**Files:**
- Create: `crates/engine/src/stretch.rs`, `crates/engine/src/renderer.rs`, `crates/engine/tests/render.rs`
- Modify: `crates/engine/src/command.rs` (add `Command`), `crates/engine/src/lib.rs` (re-exports)

**Interfaces:**
- Consumes: `Transport`, `Mixer`, `loop_edge_gain`, `LOOP_FADE_MS`, command types from Task 2
- Produces:
  - in `command.rs`: `#[derive(Clone, Copy, Debug)] pub enum Command { Play, Pause, Stop, Seek(u64), SetDirection(Direction), SetLoop(Option<LoopRegion>), SetSpeed(f32), SetGain(TrackId, f32), SetMute(TrackId, bool), SetSolo(TrackId, bool) }`
  - `pub const MIN_SPEED: f32 = 0.25; pub const MAX_SPEED: f32 = 1.5;`
  - `Stretcher::new(sample_rate: u32, max_block: usize) -> Self`; `process(&mut self, input: &[f32], output: &mut [f32])` (interleaved stereo, `input.len()/2` input frames → `output.len()/2` output frames); `reset(&mut self)`
  - `Renderer::new(tracks: Vec<Arc<AudioBuffer>>, sample_rate: u32, max_block: usize) -> Self` (allocates every scratch buffer here: input scratch sized `ceil(max_block * MAX_SPEED) + 1` frames)
  - `apply(&mut self, cmd: Command)`. `SetSpeed` clamps to `MIN_SPEED..=MAX_SPEED`. `Seek`, `SetDirection` and `SetSpeed` call `stretcher.reset()`. An invalid `SetLoop` is ignored.
  - `render(&mut self, out: &mut [f32])`: fills interleaved stereo. When not playing, it writes silence.
  - `position(&self) -> u64`, `state(&self) -> PlayState`, `loop_region(&self) -> Option<LoopRegion>` (all delegate to the transport)

Render algorithm for one block of `n = out.len()/2` frames:
1. `mixer.begin_block(m)`, where `m = n` at speed 1.0, else `m = round(n * speed)`.
2. For `i in 0..m`: `transport.next_frame()`. On `Some(f)`, write `mixer.frame(i, f) * loop_edge_gain(f, region, fade)` (gain 1.0 with no loop) into the input scratch. On `None`, write zeros.
3. At speed 1.0, copy the scratch to `out` (sample-exact). Otherwise `stretcher.process(&scratch[..2m], out)`.

Check the `signalsmith-stretch` 0.1 API on docs.rs: use its default preset for 2 channels at `sample_rate` and its interleaved process call. Use `reset` on seek. Its latency is acceptable; don't compensate for it in v1.

- [ ] **Step 1: Write failing tests** in `crates/engine/tests/render.rs` (48 kHz, tracks built in memory; block 512):

```rust
#[test] fn silent_when_stopped()             { /* render → all zeros */ }
#[test] fn speed_one_is_sample_exact()       { /* ramp track [0,1,2..]/N; Play; render 512 → out[2i]==src[i] for all i */ }
#[test] fn speed_half_consumes_half_frames() { /* SetSpeed(0.5); Play; render 512 ×10 → position()==2560 (±1) */ }
#[test] fn speed_is_clamped()                { /* SetSpeed(4.0); render 512 → position()==768 (±1); SetSpeed(0.0) → advances 128 */ }
#[test] fn reverse_renders_backwards()       { /* Seek(1000), SetDirection(Reverse), Play, speed 1 → out[0]==src[999], out[2]==src[998] */ }
#[test] fn stretched_output_is_finite_and_bounded() { /* 440 Hz sine, speed 0.75, 50 blocks: no NaN/inf, peak ≤ 1.0 */ }
#[test] fn mute_command_reaches_mixer()      { /* two tracks, SetMute(0,true), render 2 blocks → second block equals track 1 only */ }
#[test] fn invalid_loop_is_ignored()         { /* SetLoop(Some(5..5)) → no panic; loop_region()==None */ }
```

- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement** `stretch.rs`, `renderer.rs` and `Command` to the interfaces and algorithm above.
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): renderer with commands and time-stretch`.

---

### Task 5: Device output and `engine:play`

**Files:**
- Create: `crates/engine/src/device.rs`, `crates/engine/examples/play.rs`
- Modify: `crates/engine/src/lib.rs`, `Taskfile.yml`, `README.md`

**Interfaces:**
- Consumes: `Renderer`, `Command`, `PlayState`, `decode_file`
- Produces:
  - `pub fn default_output_sample_rate() -> Result<u32, EngineError>`
  - `Engine::start(tracks: Vec<Arc<AudioBuffer>>) -> Result<Engine, EngineError>`: opens the default output device (WASAPI shared) at its default config, as stereo f32. If the device has more channels, the first two are written and the rest silenced. Creates `Renderer` with `max_block` = the device's maximum buffer size, or 4096 if unknown. An `rtrb` queue of 256 commands. An `Arc<AtomicU64>` position and `Arc<AtomicU8>` state stored after each render.
  - `send(&mut self, cmd: Command) -> Result<(), EngineError>` (`EngineError::QueueFull` if the queue is full)
  - `position(&self) -> u64`, `state(&self) -> PlayState`, `sample_rate(&self) -> u32`
  - `#[derive(thiserror::Error, Debug)] pub enum EngineError { NoOutputDevice, Device(String), QueueFull }`
  - The stream's error callback stores the last error. `Engine::last_error(&self) -> Option<String>`.

The callback body is exactly: drain the queue into `renderer.apply`, `renderer.render(out)`, then store position and state. Nothing else.

- [ ] **Step 1: Implement `device.rs`.** There is no automated test because it needs real hardware. The logic it calls is already covered by Task 4.

- [ ] **Step 2: Write `examples/play.rs`.** Usage: `play <file>... [--speed X] [--loop START_S END_S] [--reverse] [--mute N] [--solo N]`. It decodes every file at `default_output_sample_rate()`, starts the `Engine`, sends commands from the flags plus `Play`, and prints `position / length` in seconds about 5×/s. It exits when the state becomes `Stopped`, or on Ctrl+C. Several files play as separate tracks, so stems can be tested later. Use `std::env::args` with no CLI crate.

- [ ] **Step 3: Taskfile + README.** Add task `engine:play` (`cargo run --release -p mutor-engine --example play -- {{.CLI_ARGS}}`) and a README row with an example: `task engine:play -- "C:\Music\song.mp3" --speed 0.75 --loop 30 45`.

- [ ] **Step 4: Manual check** (the user, with headphones or speakers), on a real mp3 and a real m4a:
  - `task engine:play -- <song.mp3>`: plays at the right pitch.
  - `--speed 0.5`: half speed, same pitch.
  - `--loop 30 35`: repeats with no click at the wrap.
  - `--reverse`: plays backwards.
  - Two files with `--mute 0`: only the second is heard.

  Expected: all five sound right with no dropouts. If any fails, fix it before committing.

- [ ] **Step 5: Run** `task check`. Expected: PASS.

- [ ] **Step 6: Commit** `feat(engine): cpal output device and play example`.
