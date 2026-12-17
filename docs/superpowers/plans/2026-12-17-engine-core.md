# Engine Core Implementation Plan (plan 1 of 4)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Rust crate `mutor-engine` that decodes audio files and plays several tracks together through the default Windows output, with play/pause/stop/seek, loop, reverse, speed without pitch change and per-track gain/mute/solo, plus a `task engine:play` command to hear it.

**Architecture:** Pure, device-free logic (`Transport`, `Mixer`, `Renderer`) does all the work and is unit-tested offline. A thin `Engine` wraps a cpal output stream: the audio callback only calls `Renderer::render`, and receives `Command`s through a lock-free `rtrb` queue. The playback position goes back through an atomic.

**Tech Stack:** Rust 1.99 (edition 2024), cpal 0.18 (WASAPI), symphonia 0.6, rubato 5, signalsmith-stretch 0.1, rtrb 0.4, thiserror 2, hound 3.5 (tests and example), go-task 3.54.

**Spec:** `docs/superpowers/specs/2026-12-17-mutor-practice-studio-design.md` (§5.2 is this plan; the rest is context.)

**Later plans:** 2 = analysis worker, 3 = Tauri app + studio UI + sessions, 4 = recording, sound check and monitoring. This plan has no input/recording code.

## Global Constraints

- License: any open-source or free-to-use dependency is allowed (GPL and non-commercial included). Prefer the most capable option. Every new dependency gets a line in `ATTRIBUTIONS.md` (`name — license — url`).
- Real-time rule: no allocation, locks, I/O or logging in the audio callback or anything it calls (`Renderer::render` and below). Every buffer is allocated before the stream starts.
- Speed range is clamped to **0.25×–1.5×**. At exactly 1.0× the stretcher is bypassed, so output is sample-exact.
- Supported inputs: mp3, wav, ogg/vorbis, flac, aac/m4a.
- Internal format: 32-bit float, **stereo**, at the output device's sample rate (mono sources are duplicated to both channels).
- Positions are in frames (`u64`) of the device-rate buffers.
- Every project command is a task in `Taskfile.yml` and listed in `README.md`'s "Commands" table, added in the same task that introduces it.
- Keep it minimal: no features, options or abstractions beyond the task. No new dependency unless the task names it.
- Commits: Conventional Commits, straight to `main`, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Verification for every task: `task check` (fmt check + clippy `-D warnings` + all tests) passes with no warnings.

## Review Focus

1. **Muting/soloing or changing gain while playing must not click.** Gain changes ramp linearly across one render block. Task 10.
2. **Loop wrap must not click.** 5 ms fade at the loop edges. Task 8 (function) and Task 11 (applied).
3. **A file at a different sample rate (44.1 kHz song, 48 kHz device) must play at the correct pitch and length.** Task 4.
4. **Seeking past the end, or a loop region outside the song, must not panic or play garbage.** Tasks 5 and 6.
5. **Tracks of slightly different lengths** (stems often differ by a few frames) must not read out of bounds. Task 9.

---

## File structure

```
Cargo.toml                      workspace (members: crates/engine)
Taskfile.yml                    project commands
README.md                       + "Commands" table
ATTRIBUTIONS.md                 third-party licenses
.gitignore                      + /target
crates/engine/Cargo.toml
crates/engine/src/lib.rs        module list + public re-exports
crates/engine/src/buffer.rs     AudioBuffer (stereo f32 at a sample rate)
crates/engine/src/decode.rs     decode_file(): symphonia + rubato → AudioBuffer
crates/engine/src/command.rs    PlayState, Direction, LoopRegion, TrackId, Command
crates/engine/src/transport.rs  Transport state machine, loop_edge_gain()
crates/engine/src/mixer.rs      Mixer: per-track gain/mute/solo with ramps
crates/engine/src/stretch.rs    Stretcher: wraps signalsmith-stretch
crates/engine/src/renderer.rs   Renderer: applies Commands, renders interleaved stereo blocks
crates/engine/src/device.rs     Engine: cpal output stream + rtrb queue + atomic position
crates/engine/examples/play.rs  CLI to hear the engine
crates/engine/tests/fixtures/mod.rs  test helper: write sine WAVs with hound
crates/engine/tests/decode.rs
crates/engine/tests/render.rs
```

---

### Task 1: Workspace and task runner

**Files:**
- Create: `Cargo.toml`, `Taskfile.yml`, `ATTRIBUTIONS.md`, `crates/engine/Cargo.toml`, `crates/engine/src/lib.rs`
- Modify: `README.md`, `.gitignore`

**Interfaces:**
- Produces: an empty crate `mutor-engine` that builds, and the tasks below.

- [ ] **Step 1: Scaffold.** Root `Cargo.toml`: `[workspace]`, `resolver = "3"`, `members = ["crates/engine"]`. `crates/engine/Cargo.toml`: name `mutor-engine`, version `0.1.0`, edition `2024`, license `Apache-2.0`, no dependencies yet. `lib.rs` contains only a crate doc comment (`//! mutor real-time audio engine.`). Add `/target` to `.gitignore`. `ATTRIBUTIONS.md`: title `# Third-party licenses` and the line `Each dependency: name — license — url.`

- [ ] **Step 2: Taskfile.** `Taskfile.yml` with `version: '3'` and these tasks, each with a `desc:`:

| task | command |
|---|---|
| `test` | `cargo test --workspace` |
| `lint` | `cargo clippy --workspace --all-targets -- -D warnings` |
| `fmt` | `cargo fmt --all` |
| `fmt:check` | `cargo fmt --all -- --check` |
| `check` | runs `fmt:check`, `lint`, `test` in that order (as `cmds: - task: …`) |

- [ ] **Step 3: README.** Below the existing text, add `## Commands`, the line "Requires Rust (MSVC toolchain) and [Task](https://taskfile.dev). Run `task --list` to see all tasks.", then a markdown table `| Command | What it does |` with one row per task above (`task test`, …).

- [ ] **Step 4: Verify.** Run `task check`. Expected: all pass (0 tests).

- [ ] **Step 5: Commit** `chore: add cargo workspace and Taskfile`.

---

### Task 2: AudioBuffer, DecodeError and the WAV test helper

**Files:**
- Create: `crates/engine/src/buffer.rs`, `crates/engine/src/decode.rs` (only the error type), `crates/engine/tests/fixtures/mod.rs`, `crates/engine/tests/buffer.rs`
- Modify: `crates/engine/Cargo.toml`, `crates/engine/src/lib.rs`, `ATTRIBUTIONS.md`

**Interfaces:**
- Produces:
  - `pub struct AudioBuffer { pub sample_rate: u32, pub left: Vec<f32>, pub right: Vec<f32> }` with `pub fn frames(&self) -> u64` (= `left.len()`), derive `Debug, Clone, PartialEq`
  - `#[derive(thiserror::Error, Debug)] pub enum DecodeError { #[error("io: {0}")] Io(#[from] std::io::Error), #[error("unsupported format: {0}")] Unsupported(String), #[error("corrupt audio: {0}")] Corrupt(String) }`
  - lib re-exports `AudioBuffer`, `DecodeError`
  - test helper `fixtures::write_sine(path: &Path, freq_hz: f32, secs: f32, rate: u32, channels: u16)`: 16-bit PCM WAV, amplitude 0.5, same signal on every channel

- [ ] **Step 1: Dependencies.** `thiserror = "2"`; dev-dependencies `hound = "3.5"`, `tempfile = "3"`. Add all three to `ATTRIBUTIONS.md`.
- [ ] **Step 2: Write the failing test** `crates/engine/tests/buffer.rs`:
```rust
mod fixtures;
#[test] fn frames_counts_left_channel() { let b = AudioBuffer { sample_rate: 48_000, left: vec![0.0; 10], right: vec![0.0; 10] }; assert_eq!(b.frames(), 10); }
#[test] fn write_sine_creates_readable_wav() { /* tempdir; write_sine(p, 440.0, 0.5, 44_100, 1); hound reader: spec.channels==1, spec.sample_rate==44_100, len()==22_050 */ }
```
- [ ] **Step 3: Run** `task test`. Expected: FAIL to compile.
- [ ] **Step 4: Implement** `buffer.rs`, the error enum in `decode.rs`, `fixtures/mod.rs`, lib re-exports.
- [ ] **Step 5: Run** `task check`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(engine): audio buffer, decode error and wav fixture helper`.

---

### Task 3: Decode files (no resampling)

**Files:**
- Modify: `crates/engine/src/decode.rs`, `crates/engine/Cargo.toml`, `crates/engine/src/lib.rs`, `ATTRIBUTIONS.md`
- Create: `crates/engine/tests/decode.rs`

**Interfaces:**
- Consumes: `AudioBuffer`, `DecodeError`, `fixtures::write_sine` (Task 2)
- Produces: `pub fn decode_file(path: &Path, target_rate: u32) -> Result<AudioBuffer, DecodeError>` (re-exported from lib). In this task, if the source rate differs from `target_rate`, return `Err(DecodeError::Unsupported("resampling not implemented".into()))`. Task 4 replaces that.

- [ ] **Step 1: Dependency.** `symphonia = { version = "0.6", features = ["mp3", "aac", "isomp4"] }` (defaults already include wav, flac, ogg, vorbis). Add to `ATTRIBUTIONS.md` (MPL-2.0).
- [ ] **Step 2: Write failing tests** in `crates/engine/tests/decode.rs`:
```rust
#[test] fn decodes_mono_wav_to_stereo() { /* 1.0 s 440 Hz mono 48k → decode_file(_, 48_000): frames()==48_000, sample_rate==48_000, left==right, peak abs in 0.45..=0.55 */ }
#[test] fn decodes_stereo_wav() { /* 0.5 s stereo 48k → frames()==24_000 */ }
#[test] fn missing_file_is_io_error() { assert!(matches!(decode_file(Path::new("does-not-exist.wav"), 48_000), Err(DecodeError::Io(_)))); }
#[test] fn garbage_file_is_unsupported() { /* write b"not audio at all" to x.wav → matches Err(Unsupported(_) | Corrupt(_)) */ }
```
- [ ] **Step 3: Run** `task test`. Expected: FAIL.
- [ ] **Step 4: Implement `decode_file`.** Open the file (an io error → `Io`), probe with the extension as a hint (failing to probe → `Unsupported`), take the default audio track, and decode every packet to f32. A decode error on a single packet is skipped, which is common at mp3 ends. Fold to stereo: mono → duplicate, >2 channels → first two. Check the symphonia 0.6 API on docs.rs, since it differs from 0.5.
- [ ] **Step 5: Run** `task check`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(engine): decode audio files to stereo f32`.

---

### Task 4: Resample on decode

**Files:**
- Modify: `crates/engine/src/decode.rs`, `crates/engine/Cargo.toml`, `ATTRIBUTIONS.md`, `crates/engine/tests/decode.rs`

**Interfaces:**
- Consumes: `decode_file` (Task 3)
- Produces: same signature. When the rates differ it now resamples instead of returning `Unsupported`.

- [ ] **Step 1: Dependency.** `rubato = "5"`. Add to `ATTRIBUTIONS.md`.
- [ ] **Step 2: Write failing test** (add to `tests/decode.rs`):
```rust
#[test] fn decodes_and_resamples_to_target_rate() {
    // 1.0 s, 440 Hz, mono, 44_100 Hz → decode at 48_000
    let buf = decode_file(&wav, 48_000).unwrap();
    assert_eq!(buf.sample_rate, 48_000);
    assert!((buf.frames() as i64 - 48_000).abs() <= 64);
    assert_eq!(buf.left, buf.right);
    // pitch preserved: zero crossings in the middle 0.5 s ≈ 440 (±3)
}
```
- [ ] **Step 3: Run** `task test`. Expected: FAIL (Unsupported).
- [ ] **Step 4: Implement** resampling of both channels with rubato's FFT fixed-input resampler. Process in chunks, flush the tail, and trim to `round(frames * target / source)`, so the length is preserved.
- [ ] **Step 5: Run** `task check`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(engine): resample decoded audio to the device rate`.

---

### Task 5: Shared types and forward transport

**Files:**
- Create: `crates/engine/src/command.rs`, `crates/engine/src/transport.rs` (unit tests in-file `#[cfg(test)] mod tests`)
- Modify: `crates/engine/src/lib.rs`

**Interfaces:**
- Produces (`command.rs`, re-exported from lib):
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum PlayState { Stopped, Playing, Paused }`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Direction { Forward, Reverse }`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct LoopRegion { pub start: u64, pub end: u64 }` (end exclusive)
  - `pub type TrackId = usize;`
- Produces (`transport.rs`):
  - `pub struct Transport`, `Transport::new(length: u64) -> Self` (Stopped, position 0, Forward, no loop)
  - `play(&mut self)`, `pause(&mut self)`, `stop(&mut self)` (Stopped, position → 0; Task 6 changes this to the loop start when a loop is set)
  - `seek(&mut self, frame: u64)`: clamps to `length`
  - `next_frame(&mut self) -> Option<u64>`: if Playing, returns the frame to read now and advances one frame. Otherwise `None`. Reaching `length` sets Stopped with position 0.
  - `position(&self) -> u64`, `state(&self) -> PlayState`

- [ ] **Step 1: Write failing tests** (length 100):
```rust
#[test] fn stopped_yields_nothing()           { assert_eq!(Transport::new(100).next_frame(), None); }
#[test] fn forward_reads_consecutive_frames() { /* play; next_frame ×3 == Some(0),Some(1),Some(2); position()==3 */ }
#[test] fn forward_end_stops()                { /* seek(99); play; Some(99); then None; state()==Stopped; position()==0 */ }
#[test] fn seek_clamps_to_length()            { /* seek(1_000) → position()==100 */ }
#[test] fn pause_keeps_position()             { /* play, next×3, pause → position()==3, next_frame()==None, state()==Paused */ }
#[test] fn stop_resets_to_zero()              { /* play, next×3, stop → position()==0, state()==Stopped */ }
```
- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): transport with play, pause, stop and seek`.

---

### Task 6: Transport loop

**Files:**
- Modify: `crates/engine/src/transport.rs`

**Interfaces:**
- Consumes: `Transport`, `LoopRegion` (Task 5)
- Produces:
  - `#[derive(Debug, PartialEq, Eq)] pub enum LoopError { Empty }`
  - `set_loop(&mut self, region: Option<LoopRegion>) -> Result<(), LoopError>`: clamps `end` to `length`. `Err(Empty)` if `start >= end` after clamping (the loop is left unchanged). `None` clears it.
  - `loop_region(&self) -> Option<LoopRegion>`
  - Forward rule: after reading frame `p` the position becomes `p+1`. If a loop is set and `p` was inside the loop and `p+1 == loop.end`, the position wraps to `loop.start`. A position outside the loop plays normally and only wraps once it has entered the loop.
  - `stop()`: position → `loop.start` if a loop is set, else 0.

- [ ] **Step 1: Write failing tests** (length 100):
```rust
#[test] fn forward_loop_wraps()                 { /* set_loop(10..20), seek(18), play: 18,19,10,11 */ }
#[test] fn seek_outside_loop_plays_until_end()  { /* loop 10..20, seek(30), play: reads 30..=99 in order, then None */ }
#[test] fn set_loop_clamps_and_rejects_empty()  { /* Some(90..500) → Ok, loop_region()==Some(90..100); Some(100..500) → Err(Empty); Some(5..5) → Err(Empty); loop_region() still 90..100 */ }
#[test] fn clear_loop()                         { /* set_loop(None) → loop_region()==None */ }
#[test] fn stop_returns_to_loop_start()         { /* loop 10..20, seek(15), play, stop → position()==10 */ }
```
- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS (including Task 5's tests).
- [ ] **Step 5: Commit** `feat(engine): loop regions in the transport`.

---

### Task 7: Transport reverse

**Files:**
- Modify: `crates/engine/src/transport.rs`

**Interfaces:**
- Consumes: `Transport`, `Direction` (Tasks 5–6)
- Produces:
  - `set_direction(&mut self, d: Direction)`, `direction(&self) -> Direction`
  - Reverse rule: with position `p`, it reads `p-1`, then the position becomes `p-1`. If a loop is set and `p-1 == loop.start` while it was inside the loop, the position wraps to `loop.end`. Reading frame 0 without a loop sets Stopped with position 0. A position of 0 in reverse yields `None` and sets Stopped.

- [ ] **Step 1: Write failing tests** (length 100):
```rust
#[test] fn reverse_reads_backwards() { /* seek(5), set_direction(Reverse), play: 4,3,2 */ }
#[test] fn reverse_loop_wraps()      { /* loop 10..20, seek(11), Reverse, play: 10,19,18 */ }
#[test] fn reverse_at_zero_stops()   { /* seek(1), Reverse, play: Some(0), then None, state()==Stopped */ }
#[test] fn direction_defaults_forward() { assert_eq!(Transport::new(100).direction(), Direction::Forward); }
```
- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): reverse playback in the transport`.

---

### Task 8: Loop edge fade

**Files:**
- Modify: `crates/engine/src/transport.rs`

**Interfaces:**
- Consumes: `LoopRegion`
- Produces:
  - `pub const LOOP_FADE_MS: u32 = 5;`
  - `pub fn loop_edge_gain(frame: u64, region: LoopRegion, fade_frames: u64) -> f32`
  - Rule: with `len = end - start` and `fade = min(fade_frames, len / 2)`: if `fade == 0` or the frame is outside `[start, end)`, return 1.0. Otherwise return `min(1.0, (frame - start) / fade, (end - frame) / fade)` as f32.

- [ ] **Step 1: Write failing tests:**
```rust
#[test] fn loop_edge_gain_fades_at_edges() { /* region 100..200, fade 10: f(100)==0.0, f(105)==0.5, f(110)==1.0, f(195)==0.5, f(150)==1.0 */ }
#[test] fn loop_edge_gain_short_region()   { /* region 100..110, fade 10 → f(105)==1.0, f(100)==0.0 */ }
#[test] fn loop_edge_gain_outside_is_one() { /* region 100..200, fade 10: f(50)==1.0, f(200)==1.0 */ }
#[test] fn loop_edge_gain_zero_fade_is_one() { /* fade 0: f(100)==1.0 */ }
```
- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): anti-click fade at loop edges`.

---

### Task 9: Mixer (gain, mute, solo)

**Files:**
- Create: `crates/engine/src/mixer.rs` (unit tests in-file)
- Modify: `crates/engine/src/lib.rs`

**Interfaces:**
- Consumes: `AudioBuffer`, `TrackId`
- Produces:
  - `Mixer::new(tracks: Vec<Arc<AudioBuffer>>) -> Self` (every gain 1.0, unmuted, unsoloed)
  - `set_gain(&mut self, id: TrackId, gain: f32)` (clamped `0.0..=2.0`), `set_mute(&mut self, id: TrackId, muted: bool)`, `set_solo(&mut self, id: TrackId, soloed: bool)`. An unknown id is ignored.
  - `begin_block(&mut self, frames: usize)`: computes each track's effective gain for this block. In this task gains apply immediately; Task 10 adds ramping.
  - `frame(&self, index_in_block: usize, source_frame: u64) -> (f32, f32)`: the mixed stereo sample. A source frame past a track's end reads as 0.0.
  - `length(&self) -> u64`: the longest track's frame count
  - private `fn effective_gain(gain: f32, muted: bool, soloed: bool, any_solo: bool) -> f32`: 0 if muted. If `any_solo`, 0 unless soloed. Otherwise `gain`. Mute wins over solo.
  - No allocation after `new`.

- [ ] **Step 1: Write failing tests** (constant-value tracks: track 0 all 0.1, track 1 all 0.2, length 1000 unless noted). Every assertion is made after calling `begin_block(64)` twice, so it holds once Task 10 adds ramps:
```rust
#[test] fn mixes_tracks_by_sum()           { /* frame(0,0) ≈ (0.3,0.3) */ }
#[test] fn mute_silences_track()           { /* set_mute(1,true) → ≈ (0.1,0.1) */ }
#[test] fn solo_plays_only_soloed_tracks() { /* set_solo(1,true) → ≈ (0.2,0.2) */ }
#[test] fn mute_beats_solo()               { /* set_solo(1,true); set_mute(1,true) → (0.0,0.0) */ }
#[test] fn gain_scales_track()             { /* set_gain(0,2.0) → ≈ (0.4,0.4); set_gain(0,9.0) clamps to 2.0 */ }
#[test] fn shorter_track_reads_as_silence(){ /* track0 len 10 (0.1), track1 len 5 (0.2): frame(_,7) ≈ (0.1,0.1); length()==10 */ }
#[test] fn unknown_track_id_is_ignored()   { /* set_gain(99,0.0) no panic; output unchanged */ }
```
Use `assert!((a - b).abs() < 1e-6)` for ≈.
- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): mixer with gain, mute and solo`.

---

### Task 10: Mixer gain ramps

**Files:**
- Modify: `crates/engine/src/mixer.rs`

**Interfaces:**
- Consumes: `Mixer` (Task 9)
- Produces: same API. Each track keeps `current_gain` and `target_gain`. `begin_block(frames)` sets `current = previous target` and computes the new `target`. `frame(i, _)` uses `current + (target - current) * (i + 1) / frames`, a linear ramp that reaches the target exactly on the block's last frame.

- [ ] **Step 1: Write failing test:**
```rust
#[test] fn gain_change_ramps_over_one_block() {
    // one track, all 1.0; begin_block(100) once (gain 1.0 settled); set_gain(0, 0.0); begin_block(100)
    // frame(0,_).0 ≈ 0.99, frame(49,_).0 ≈ 0.5, frame(99,_).0 ≈ 0.0
    // begin_block(100) again → every frame ≈ 0.0
}
#[test] fn mute_ramps_too() { /* same shape via set_mute(0,true): frame(49,_).0 ≈ 0.5 */ }
```
- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS (Task 9's tests still pass).
- [ ] **Step 5: Commit** `feat(engine): click-free gain ramps in the mixer`.

---

### Task 11: Commands and Renderer at normal speed

**Files:**
- Create: `crates/engine/src/renderer.rs`, `crates/engine/tests/render.rs`
- Modify: `crates/engine/src/command.rs`, `crates/engine/src/lib.rs`

**Interfaces:**
- Consumes: `Transport` (+ `set_loop`, `set_direction`, `loop_region`), `LoopError`, `loop_edge_gain`, `LOOP_FADE_MS` (Tasks 5–8); `Mixer` (Tasks 9–10)
- Produces:
  - in `command.rs`: `#[derive(Clone, Copy, Debug, PartialEq)] pub enum Command { Play, Pause, Stop, Seek(u64), SetDirection(Direction), SetLoop(Option<LoopRegion>), SetSpeed(f32), SetGain(TrackId, f32), SetMute(TrackId, bool), SetSolo(TrackId, bool) }`
  - `pub const MIN_SPEED: f32 = 0.25; pub const MAX_SPEED: f32 = 1.5;`
  - `Renderer::new(tracks: Vec<Arc<AudioBuffer>>, sample_rate: u32, max_block: usize) -> Self`. Transport length = `mixer.length()`. `fade_frames = sample_rate * LOOP_FADE_MS / 1000`. Allocates the input scratch here: `2 * (ceil(max_block * MAX_SPEED) + 1)` floats.
  - `apply(&mut self, cmd: Command)`: `SetSpeed` stores the value clamped to `MIN_SPEED..=MAX_SPEED`. Rendering uses it only from Task 13. An invalid `SetLoop` is ignored.
  - `render(&mut self, out: &mut [f32])`: interleaved stereo, `n = out.len()/2` frames (n ≤ max_block). In this task it always renders at 1.0×: `mixer.begin_block(n)`, then for each `i`: `transport.next_frame()`. On `Some(f)`, write `mixer.frame(i, f)` × `loop_edge_gain(f, region, fade_frames)` (×1.0 without a loop) to `out[2i], out[2i+1]`. On `None`, write zeros.
  - `position(&self) -> u64`, `state(&self) -> PlayState`, `loop_region(&self) -> Option<LoopRegion>`, `speed(&self) -> f32`

- [ ] **Step 1: Write failing tests** in `tests/render.rs` (48 kHz, tracks built in memory, block 512):
```rust
#[test] fn silent_when_stopped()        { /* render → all zeros */ }
#[test] fn speed_one_is_sample_exact()  { /* track left[i]=right[i]=i as f32/100_000; Play; render 512 → out[2i]==src[i] for i<512 */ }
#[test] fn reverse_renders_backwards()  { /* Seek(1000), SetDirection(Reverse), Play → out[0]==src[999], out[2]==src[998] */ }
#[test] fn mute_command_reaches_mixer() { /* tracks 0.1 and 0.2; SetMute(0,true); Play; render 2 blocks → second block all ≈ 0.2 */ }
#[test] fn invalid_loop_is_ignored()    { /* SetLoop(Some(5..5)) → no panic; loop_region()==None */ }
#[test] fn loop_edges_are_faded()       { /* constant 1.0 track; SetLoop(Some(0..48_000)); Play; render 512 → out[0]==0.0, out[2*240]≈1.0 (5 ms = 240 frames) */ }
#[test] fn speed_is_stored_clamped()    { /* SetSpeed(4.0) → speed()==1.5; SetSpeed(0.0) → 0.25 */ }
```
- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): command-driven renderer`.

---

### Task 12: Stretcher

**Files:**
- Create: `crates/engine/src/stretch.rs` (unit tests in-file)
- Modify: `crates/engine/Cargo.toml`, `crates/engine/src/lib.rs`, `ATTRIBUTIONS.md`

**Interfaces:**
- Produces:
  - `pub struct Stretcher`, `Stretcher::new(sample_rate: u32) -> Self`: signalsmith-stretch's default preset for 2 channels
  - `process(&mut self, input: &[f32], output: &mut [f32])`: interleaved stereo. It turns `input.len()/2` frames into `output.len()/2` frames, so the input/output ratio sets the speed and pitch is preserved.
  - `reset(&mut self)`
  - No allocation in `process`.

- [ ] **Step 1: Dependency.** `signalsmith-stretch = "0.1"` (MIT). It builds C++ through `cc`, and the MSVC toolchain is installed. Add to `ATTRIBUTIONS.md`. Check the crate's API on docs.rs for its preset constructor and process call.
- [ ] **Step 2: Write failing tests:**
```rust
#[test] fn output_is_finite_and_bounded() { /* 440 Hz sine amp 0.5, 48k; 50 blocks of 512 in → 683 out (0.75×): no NaN/inf, peak ≤ 1.0 */ }
#[test] fn preserves_pitch()              { /* after 20 warm-up blocks, zero-crossing rate of 5 more output blocks ≈ 440 Hz (±10) */ }
#[test] fn reset_clears_state()           { /* process noise, reset, process silence → output all |s| < 1e-6 after the stretcher's latency (check docs for latency; skip that many frames) */ }
```
- [ ] **Step 3: Run** `task test`. Expected: FAIL.
- [ ] **Step 4: Implement.**
- [ ] **Step 5: Run** `task check`. Expected: PASS.
- [ ] **Step 6: Commit** `feat(engine): time-stretch wrapper`.

---

### Task 13: Speed in the Renderer

**Files:**
- Modify: `crates/engine/src/renderer.rs`, `crates/engine/tests/render.rs`

**Interfaces:**
- Consumes: `Renderer` (Task 11), `Stretcher` (Task 12)
- Produces: same API. `render` now does the following:
  - At speed exactly 1.0, use the Task 11 path unchanged (sample-exact).
  - Otherwise, with `m = round(n * speed)`: `mixer.begin_block(m)`, fill `m` frames into the input scratch using the Task 11 per-frame rule, then `stretcher.process(&scratch[..2m], out)`.
  - `Seek`, `SetDirection` and `SetSpeed` (when the value changes) call `stretcher.reset()`.

- [ ] **Step 1: Write failing tests** (add to `tests/render.rs`):
```rust
#[test] fn speed_half_consumes_half_frames() { /* SetSpeed(0.5); Play; render 512 ×10 → position()==2560 (±1) */ }
#[test] fn speed_is_clamped_when_rendering() { /* SetSpeed(4.0); Play; render 512 → position()==768 (±1). New renderer, SetSpeed(0.0) → 128 (±1) */ }
#[test] fn stretched_output_is_finite()      { /* 440 Hz sine, SetSpeed(0.75), 50 blocks: no NaN/inf, peak ≤ 1.0 */ }
```
- [ ] **Step 2: Run** `task test`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS (Task 11's `speed_one_is_sample_exact` still passes).
- [ ] **Step 5: Commit** `feat(engine): playback speed without pitch change`.

---

### Task 14: Engine (audio device)

**Files:**
- Create: `crates/engine/src/device.rs`
- Modify: `crates/engine/Cargo.toml`, `crates/engine/src/lib.rs`, `ATTRIBUTIONS.md`

**Interfaces:**
- Consumes: `Renderer`, `Command`, `PlayState` (Tasks 11–13)
- Produces:
  - `#[derive(thiserror::Error, Debug)] pub enum EngineError { #[error("no output device")] NoOutputDevice, #[error("audio device: {0}")] Device(String), #[error("command queue full")] QueueFull }`
  - `pub fn default_output_sample_rate() -> Result<u32, EngineError>`
  - `Engine::start(tracks: Vec<Arc<AudioBuffer>>) -> Result<Engine, EngineError>`: opens the default output device of the default host (WASAPI) at its default config, as f32. It writes the first two channels and silences any others. Creates `Renderer` with `max_block` = the device's maximum buffer size, or 4096 if unknown. The callback renders into a stereo scratch preallocated to `2 * max_block`; if the device asks for more, it renders in `max_block` chunks. Uses an `rtrb` queue of 256 commands, an `Arc<AtomicU64>` position and an `Arc<AtomicU8>` state.
  - `send(&mut self, cmd: Command) -> Result<(), EngineError>` (`QueueFull` when full)
  - `position(&self) -> u64`, `state(&self) -> PlayState`, `sample_rate(&self) -> u32`, `last_error(&self) -> Option<String>`. The stream's error callback stores the error in an `Arc<Mutex<Option<String>>>`. That's allowed: the error callback is not the audio callback.
  - The audio callback does exactly this: drain the queue into `renderer.apply`, render, then store position and state (`Ordering::Relaxed`). Nothing else.

- [ ] **Step 1: Dependencies.** `cpal = "0.18"`, `rtrb = "0.4"`. Add to `ATTRIBUTIONS.md`.
- [ ] **Step 2: Write the test** (in-file): `#[test] #[ignore = "needs an audio device"] fn starts_and_reports_position()`. It starts with a 1 s silent track, sends `Play`, sleeps 200 ms, and asserts `position() > 0` and `state()==Playing`. Run it once by hand with `cargo test -p mutor-engine -- --ignored` and record the result in the report.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `task check`. Expected: PASS (the ignored test is skipped).
- [ ] **Step 5: Commit** `feat(engine): cpal output engine with lock-free commands`.

---

### Task 15: `play` example and `task engine:play`

**Files:**
- Create: `crates/engine/examples/play.rs`
- Modify: `Taskfile.yml`, `README.md`

**Interfaces:**
- Consumes: `decode_file`, `default_output_sample_rate`, `Engine`, `Command`, `LoopRegion`, `Direction`
- Produces:
  - CLI: `play <file>... [--speed X] [--loop START_S END_S] [--reverse] [--mute N] [--solo N]`, using `std::env::args` with no CLI crate. `--mute`/`--solo` can repeat.
  - It decodes every file at `default_output_sample_rate()` (each file is one track), starts the `Engine`, and sends commands from the flags. `--reverse` first seeks to the end. Then it sends `Play`.
  - It prints `\r{pos:.1}s / {len:.1}s` about 5×/s and exits when the state is `Stopped`.
  - Bad arguments print usage and exit with code 2. A decode error prints `file: error` and exits with code 1.

- [ ] **Step 1: Write `play.rs`.**
- [ ] **Step 2: Taskfile + README.** Task `engine:play`: `cargo run --release -p mutor-engine --example play -- {{.CLI_ARGS}}`, desc "Play audio files through the engine". README row: `task engine:play -- <file>... [--speed X] [--loop START END] [--reverse] [--mute N] [--solo N]`, with the example `task engine:play -- "C:\Music\song.mp3" --speed 0.75 --loop 30 45`.
- [ ] **Step 3: Smoke check.** Run `task engine:play -- <a wav written by the fixture helper or any short file>` and confirm it prints the position and exits on its own. Run `task engine:play` with no args and confirm usage is printed with exit code 2.
- [ ] **Step 4: Run** `task check`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(engine): play example and engine:play task`.

---

### Listening check (the user, after Task 15)

On a real mp3 and m4a, with headphones or speakers:
1. `task engine:play -- <song>` plays at the right pitch.
2. `--speed 0.5` plays at half speed with the same pitch.
3. `--loop 30 35` repeats with no click at the wrap.
4. `--reverse` plays backwards.
5. Two files with `--mute 0` play only the second.

---

## Outcome (closed 2026-12-17, approved by the user)

Built in commits `9bfe6da..b8e79c7`: 15 tasks plus one final-review fix wave. 62 tests, plus the device test.

### Carried into later plans (must be addressed there)

Plan 3 (app + studio UI):
- Loop-entry fade only after a real wrap. Add a `wrapped` flag to Transport. Currently a loop set while playing outside it clicks once on entry.
- Declick pause, stop and seek: ramp to 0 over 5 ms, apply the command, ramp back up.
- Don't reset the stretcher on every speed change. Reset only when leaving 1.0×, and pre-roll with `Stretch::seek` on seek/direction. Otherwise every speed change gives about 0.1 s of silence and a dragged slider stutters.
- Make internals `pub(crate)`. Only `Renderer`, `Engine`, `decode_file` and the shared types stay public.
- The playhead lags the audible output by the stretcher and device latency. Compensate in the chord lane.
- Engine doesn't follow default-device changes (for example, headphones plugged in).

Plan 4 (recording + monitoring):
- Mixer ramps last one block. Exclusive-mode blocks of 64–128 frames need a fixed ramp of about 5 ms carried across blocks.
- Mono output devices are rejected. Fold down to mono instead.
- WASAPI runs the error callback on the audio thread (`to_string` plus Mutex, once, when the stream dies).

Accepted as is: output is hard-clipped to ±1 (a limiter can come later); `ATTRIBUTIONS.md` lists direct dependencies only; truncated files play what was decoded.
