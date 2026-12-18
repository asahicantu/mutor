# Studio App Implementation Plan (plan 3a)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development to implement this plan task by task.

**Goal:** `task run` opens the mutor desktop app. The user picks a song and sees the analysis appear live (tags, tempo, tuning, beats/bars, stems, chords). They play the mix at once, then the six stems. They can play, pause, stop, seek, reverse, change speed and loop a dragged region, and mute, solo or adjust the volume of any track. Reopening a song skips analysis.

**User request (2026-12-17):** "I want to just run the app like `task run` and see in a UI all the capabilities you have done."

**Architecture:** This is a Tauri v2 app in `app/`.
- The Rust backend lives in `app/src-tauri/` (crate `mutor-app`, a workspace member).
- The Svelte 5 + TypeScript UI lives in `app/src/`.
- The backend owns four things:
  - the song library: `%USERPROFILE%\Music\mutor\<sha256>\` (spec §6);
  - the analysis job, which drives the Python worker step by step over NDJSON and writes `analysis.json`;
  - the audio player, a dedicated thread owning `mutor_engine::Engine`;
  - the session state.
- The UI never touches files. It calls Tauri commands and listens to events.

**Tech stack:** Tauri 2, `tauri-plugin-dialog`, Svelte 5, Vite, TypeScript, serde/serde_json, sha2, dirs, plus the existing `mutor-engine` and `analysis/` worker.

**Spec:** `docs/superpowers/specs/2026-12-17-mutor-practice-studio-design.md` (§5.4, §5.5 and §6 are this plan). This plan also covers the plan-2 carry-over in `docs/superpowers/plans/2026-12-17-analysis-worker.md` (Outcome) and the plan-1 carry-over in `docs/superpowers/plans/2026-12-17-engine-core.md` (Outcome).

**Not in 3a:** recording and sound check (plan 4), peaks caching to `peaks/*.bin`, packaging/installer, and following the default output device when it changes.

## Global Constraints

- Real-time rule: never allocate, lock, log or do I/O in the audio callback. The app talks to the engine only through `Engine::send` / `position` / `state`.
- `mutor_engine::Engine` holds a cpal stream (not `Send`), so it lives on one player thread. Other threads reach it through a channel.
- The UI never reads or writes files. All file access is in the backend.
- Never modify or move the user's original audio file (spec anti-goal).
- Every project command is a task in `Taskfile.yml` plus a row in the README "Commands" table, in the task that introduces it.
- Every new direct dependency (Rust crate or npm package) gets a line in `ATTRIBUTIONS.md`.
- The worker is started as `uv run --project <repo>/analysis mutor-worker`. The repo path comes from `env!("CARGO_MANIFEST_DIR")` (dev-only, with a `// shortcut:` comment pointing to the packaging plan). The backend must drain the worker's stderr on its own thread.
- `analysis.json` has the same shape the Python `mutor-analyze` CLI writes (schemaVersion 1, source {path, sha256}, tags, identify, tuning, beats, separate, stems as relative paths, chords, timings_s). Rust owns it in the app; the CLI is a dev harness.
- Keep it minimal: no options or abstractions beyond each task. Conventional Commits straight to `main`, ending with the implementer's own Co-Authored-By line.
- Verification for every task: `task app:check` (cargo clippy -p mutor-app -D warnings, `npm --prefix app run check`) and `task app:test` (cargo test -p mutor-app) pass. `task check` stays green.

## Review Focus

1. **Reopening a song** finds its folder by hash and does not re-run finished steps. A half-finished analysis resumes from the first missing step. (Task 4)
2. **Worker failures** (uv missing, worker crash, a step error) show in the UI as an error for that step. The app stays alive and the mix stays playable. (Tasks 3, 4, 6)
3. **Swapping from the mix to the stems mid-playback** keeps position, play state, speed, loop and direction, with no stuck state. (Tasks 5, 6)
4. **Closing the app** stops the worker child process, the player thread and the position emitter, leaving no orphan `python` processes. (Tasks 3, 6)
5. **The UI stays responsive** during analysis and long-song decoding. Heavy work runs off the main thread, and position events go out at about 30 Hz. (Tasks 5, 6)

---

## File structure

```
app/package.json, vite.config.ts, svelte.config.js, tsconfig.json, index.html
app/src/main.ts, App.svelte
app/src/lib/api.ts                   typed wrappers for invoke/listen
app/src/lib/Header.svelte            song info, open button, analysis progress
app/src/lib/Transport.svelte         buttons, speed, position, loop readout
app/src/lib/Timeline.svelte          bar grid, chord lane, track lanes with waveform, playhead, loop drag
app/src-tauri/Cargo.toml, build.rs, tauri.conf.json, capabilities/default.json
app/src-tauri/src/main.rs, lib.rs    app setup, AppState, commands, event emitters
app/src-tauri/src/library.rs         library root, sha256 song dir, atomic JSON, session.json
app/src-tauri/src/worker.rs          Worker child process client (NDJSON)
app/src-tauri/src/job.rs             analysis job: steps in order, writes analysis.json, emits events
app/src-tauri/src/player.rs          player thread owning Engine; load tracks; peaks
```

---

### Task 1: Tauri + Svelte scaffold, `task run`

**Files:** Create `app/` (Tauri v2 + Svelte 5 + TS + Vite). Modify `Cargo.toml` (workspace member `app/src-tauri`; dev-profile opt-level), `Taskfile.yml`, `README.md`, `ATTRIBUTIONS.md`, `.gitignore` (`app/node_modules/`, `app/dist/`).

- [ ] **Step 1:** Scaffold by hand or with `npm create tauri-app@latest` non-interactively (Svelte + TS template), then trim to the file structure above.
  - Product name `mutor`, identifier `org.mutor.app`, window title `mutor`, 1280×800, min 960×600.
  - Crate name `mutor-app`, lib name `mutor_app_lib`.
  - Add `tauri-plugin-dialog` (Rust + `@tauri-apps/plugin-dialog`) with the `dialog:allow-open` capability.
  - A placeholder `App.svelte` that shows "mutor" and the result of a `ping` command returning `"pong"`.
- [ ] **Step 2: Workspace `Cargo.toml`.** Add the member. Add `[profile.dev.package.mutor-engine] opt-level = 3` and `[profile.dev.package.signalsmith-stretch] opt-level = 3`, so playback in `tauri dev` (debug) has no glitches. Comment why in one line.
- [ ] **Step 3: Tasks**, each with a `desc`:
  - `app:setup` → `npm install` (dir `app`).
  - `run` → `npm run tauri dev` (dir `app`). It depends on `app:setup`, using a `status` check that `app/node_modules` exists.
  - `app:check` → `cargo clippy -p mutor-app --all-targets -- -D warnings` and `npm --prefix app run check` (svelte-check).
  - `app:test` → `cargo test -p mutor-app`.

  Extend `check` to also run `app:check` and `app:test`. Add the README rows; the Requirements line gains Node 24 / npm.
- [ ] **Step 4:** Add a unit test `ping_returns_pong` in lib.rs.
- [ ] **Step 5:** Run `task app:setup`, `task app:check`, `task app:test`, then `task check`. All must pass. Run `npm --prefix app run build` (vite) once to prove the frontend builds. Do not launch the GUI.
- [ ] **Step 6: ATTRIBUTIONS:** tauri (MIT/Apache-2.0), tauri-plugin-dialog (MIT/Apache-2.0), svelte (MIT), vite (MIT), @sveltejs/vite-plugin-svelte (MIT), typescript (Apache-2.0), svelte-check (MIT), @tauri-apps/api and @tauri-apps/cli (MIT/Apache-2.0).
- [ ] **Step 7: Commit** `feat(app): tauri svelte scaffold and task run`.

---

### Task 2: Library and session store

**Files:** Create `app/src-tauri/src/library.rs`. Modify `lib.rs` (`mod library;`) and `Cargo.toml` (serde, serde_json, sha2, dirs, tempfile as a dev dependency).

**Interfaces:**
- `pub fn library_root() -> PathBuf` returns `dirs::audio_dir()` (falling back to `dirs::home_dir()/Music`) joined with `mutor`.
- `pub fn sha256_file(path: &Path) -> io::Result<String>` gives lowercase hex. It streams the file in 1 MiB chunks and opens it read-only.
- `pub fn song_dir(root: &Path, sha: &str) -> PathBuf` is `root/<sha>`.
- `pub fn write_json_atomic(path: &Path, value: &serde_json::Value) -> io::Result<()>` writes a temp file in the same directory, then renames it. It creates the parent directory.
- `pub fn read_json(path: &Path) -> Option<serde_json::Value>`; missing or invalid gives None.
- `#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)] pub struct Session` has these fields, with serde camelCase:
  - `schema_version: u32` (=1);
  - `source: String`;
  - `gains: Vec<f32>`, `muted: Vec<bool>` and `soloed: Vec<bool>`, indexed like the track list;
  - `speed: f32`;
  - `loop_s: Option<(f64, f64)>` in seconds, since the device rate can change.
- `pub fn load_session(dir: &Path) -> Option<Session>` and `pub fn save_session(dir: &Path, s: &Session) -> io::Result<()>` (atomic). `Session::new(source)` gives empty vectors, speed 1.0 and no loop.

- [ ] **Step 1: Write tests** (tempfile):
  - `sha256_of_known_bytes` ("abc" → `ba7816bf…15ad`);
  - `song_dir_is_root_slash_sha`;
  - `atomic_write_then_read_roundtrip`;
  - `read_json_invalid_is_none`;
  - `session_roundtrip`;
  - `sha256_does_not_modify_file` (mtime and bytes unchanged).
- [ ] **Steps 2–4:** fail → implement → `task app:check` + `task app:test` pass.
- [ ] **Step 5:** ATTRIBUTIONS lines for serde, serde_json, sha2, dirs. **Commit** `feat(app): song library and session store`.

---

### Task 3: Worker client

**Files:** Create `app/src-tauri/src/worker.rs`. Modify `lib.rs`.

**Interfaces:**
- `pub fn analysis_dir() -> PathBuf` returns `<CARGO_MANIFEST_DIR>/../../analysis`, canonicalized, with a `// shortcut: dev path; packaging plan bundles the worker`.
- `pub struct Worker` has `Worker::spawn(analysis_dir: &Path) -> Result<Worker, String>`.
  - It runs `uv run --project <dir> mutor-worker` with stdin and stdout piped and stderr piped.
  - On Windows, set `CREATE_NO_WINDOW` (`std::os::windows::process::CommandExt::creation_flags(0x08000000)`).
  - A thread reads stderr lines and forwards them to `eprintln!("[worker] …")`, so the pipe never fills.
  - Errors mention `uv` when the spawn fails with NotFound.
- `pub fn request(&mut self, task: &str, params: serde_json::Value, on_progress: &mut dyn FnMut(f64, &str)) -> Result<serde_json::Value, String>`.
  - It writes `{"id","task","params"}` plus `\n` (ids are incrementing strings) and reads stdout lines until a `result` or `error` with the same id.
  - It calls `on_progress` for each `progress` event and ignores events with other ids.
  - EOF or an unparsable line gives `Err("worker exited")` or `Err("bad worker line: …")`.
- `impl Drop for Worker` kills the child and waits.

- [ ] **Step 1: Write tests.** These spawn the real worker; uv and the analysis env are present on the dev machine.
  - `ping_roundtrip` returns `{"pong": true}`.
  - `unknown_task_is_err`.
  - `progress_is_forwarded`: the `tags` request on a small WAV written with hound or plain bytes, asserting no panic and an Ok result.
  - `drop_kills_child`: record the child pid, drop, then assert the process is gone (`tasklist /FI "PID eq <pid>"` output lacks the pid).
  - `spawn_with_bad_dir_is_err`.
- [ ] **Steps 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(app): ndjson worker client`.

---

### Task 4: Analysis job and `analysis.json`

**Files:** Create `app/src-tauri/src/job.rs`. Modify `lib.rs` and `analysis/src/mutor_analysis/cli.py` (one change, below).

**Interfaces:**
- `pub enum JobEvent { Progress { step: String, value: f64, message: String }, Updated(serde_json::Value) }`.
- `pub const STEPS: [&str; 6] = ["tags", "identify", "tuning", "beats", "separate", "chords"];`
- `pub fn run_analysis(worker: &mut Worker, source: &Path, sha: &str, dir: &Path, emit: &mut dyn FnMut(JobEvent)) -> serde_json::Value`.
  - **Load existing:** it starts from the existing `dir/analysis.json` if present, or `{schemaVersion: 1, source: {path, sha256}}`.
  - **Step order and params:** steps run in `STEPS` order, skipping any step whose key already holds a non-error value.
    - tags, identify, tuning and beats get `{"path": source}`.
    - separate gets `{"path": source, "out_dir": dir/stems}`. Its result is stored as `separate: {sample_rate, device}` plus `stems: {name: "stems/<name>.wav"}` (relative, forward slashes).
    - chords gets `{"stems": {bass, guitar, piano, other: absolute paths}}`.
    - If separate failed, chords is `{"skipped": "no stems"}`.
  - **Errors:** a step error is stored as `{"error": msg}`, and the job continues.
  - **Writes:** `timings_s[step]` is rounded to 0.1. After each step it calls `write_json_atomic(dir/analysis.json)` and `emit(Updated(json))`. Progress events are forwarded as `Progress`.
  - **Return:** the final json.
- `pub fn is_complete(a: &Value) -> bool` is true when every step key is present and none holds `error`.
- In `cli.py`, when separate fails, write `"chords": {"skipped": "no stems"}` instead of leaving the key out. Update its test (`assert a["chords"] == {"skipped": "no stems"}`).

- [ ] **Step 1: Write tests** (they use the real worker; the chord fixture is generated in Rust as 8 s of summed sines C-G-Am-F, written with hound as 32-bit float WAV):
  - `full_run_writes_all_keys` checks keys, relative stems, six stem files and non-empty chords.
  - `rerun_skips_finished_steps`: count the Progress events on a second run of a complete json; it must be zero.
  - `resumes_from_missing_step`: delete the `chords` key and rerun; only chords runs.
  - `bad_source_records_errors_and_does_not_panic`.

  Mark the full-pipeline tests `#[ignore]` only if they exceed 60 s. If so, add task `app:test:slow` (`cargo test -p mutor-app -- --ignored`) with a README row.
- [ ] **Step 1b: Contract test** `shape_matches_cli` (ignored if slow): run `mutor-analyze` (`uv run --project analysis mutor-analyze`) on the same fixture into another dir. Compare the recursive key sets of the two `analysis.json` files, ignoring `timings_s` values and `source.path`.
- [ ] **Steps 2–4:** fail → implement → pass. `task analysis:test` must still pass after the cli.py change.
- [ ] **Step 5: Commit** `feat(app): analysis job writes analysis.json via worker`.

---

### Task 5: Player thread and peaks

**Files:** Create `app/src-tauri/src/player.rs`. Modify `lib.rs`.

**Interfaces:**
- `#[derive(Serialize, Clone)] pub struct TracksInfo { sample_rate: u32, frames: u64, peaks: Vec<Vec<f32>> }` (camelCase).
- `pub fn peaks(buf: &AudioBuffer, buckets: usize) -> Vec<f32>`: the max of |left| and |right| per bucket, `buckets` values. A zero-frame buffer gives all zeros.
- `pub struct Player`, a `Send + Sync` handle:
  - `Player::start() -> Player` spawns the player thread. It owns `Option<Engine>` and receives `Msg` over a `std::sync::mpsc` channel. It mirrors position and state into `Arc<AtomicU64>`/`Arc<AtomicU8>` every ~10 ms. Sample rate comes from `default_output_sample_rate()`.
  - `fn load(&self, paths: &[PathBuf]) -> Result<TracksInfo, String>`:
    - It decodes each path with `decode_file(path, sample_rate)` on the calling thread, which is not the player thread.
    - It sends `Msg::Load(Vec<Arc<AudioBuffer>>)` and waits for the reply.
    - The player thread drops the old engine and starts a new one with the tracks.
    - It then re-applies the last speed, loop, direction and per-track gain/mute/solo (for indices that still exist), seeks to the previous position (clamped), and resumes Playing if it was playing.
    - It returns peaks with 4000 buckets per track.
  - `fn send(&self, cmd: Command) -> Result<(), String>`: forwards the command and records speed, loop, direction, gains, mute, solo and play intent for re-apply.
  - `position() -> u64`, `state() -> PlayState`, `sample_rate() -> u32` and `last_error() -> Option<String>`.
  - Drop sends `Msg::Quit` and joins the thread.

- [ ] **Step 1: Write tests:**
  - `peaks_bucket_max` and `peaks_empty_buffer` (pure).
  - `#[ignore]` device tests, run via `task app:test:device` (`cargo test -p mutor-app -- --ignored device`) with a README row:
    - `device_load_and_play_advances_position`;
    - `device_reload_keeps_position_and_speed`: load a 3 s sine, play, set speed 0.5, wait 300 ms, reload with two tracks, and assert the position is ≥ the old position and speed is still applied (position advance per 300 ms ≈ half rate ± 30%).
- [ ] **Steps 2–4:** fail → implement → pass (including `task app:test:device` on this machine).
- [ ] **Step 5: Commit** `feat(app): player thread with track reload and peaks`.

---

### Task 6: Commands, events and wiring

**Files:** Modify `lib.rs`.

**Interfaces:**
- `AppState { player: Player, current: Mutex<Option<Song>> }`, where `Song { sha, dir, source, track_names: Vec<String>, session: Session }`.
- `#[tauri::command] async fn open_song(app, state, path: String) -> Result<SongView, String>`:
  - Hash the file and create the song dir.
  - Load or create the session.
  - Read the existing analysis.json.
  - If it has `stems`, load the 6 stems into the player (track names in the `stems` order: vocals, drums, bass, guitar, piano, other). Otherwise load the original file as one track named "Mix".
  - Apply the session (gains, mute, solo, speed, loop converted from seconds to frames at the device rate).
  - Return `SongView { sha, analysis, trackNames, tracks: TracksInfo, session }`.
  - If analysis is not complete, spawn a background thread with its own `Worker` that runs `run_analysis`. Its events are emitted as:
    - Tauri event `analysis-progress` `{step, value, message}`;
    - `analysis-updated` (the json).
  - When `stems` first appears during the job, the thread calls `player.load(stems)`, emits `tracks-changed` `{trackNames, tracks}` and updates `Song`.
  - Opening a different song while a job runs: the old job finishes in the background. Its events carry `sha`, and the UI ignores events for a sha that isn't current.
  - A worker spawn failure emits `analysis-progress` with step `"worker"` and an error message, and the app keeps playing the mix.
- `#[tauri::command] fn transport(state, cmd: TransportCmd) -> Result<(), String>`.
  - `TransportCmd` is a serde-tagged enum: `play`, `pause`, `stop`, `seek {frame}`, `speed {value}`, `loop {startFrame, endFrame}`, `clearLoop`, `direction {reverse}`, `gain {track, value}`, `mute {track, on}`, `solo {track, on}`.
  - It maps each to `Command`, updates `Song.session`, and saves the session (debounced: at most once per 500 ms, done on the next command or on close).
- **Position emitter:** a thread started in `setup` emits `position` `{frame, state, sampleRate}` every 33 ms while the window exists, and stops on app exit.
- **On window close/exit:** save the session, drop the Player and the Worker (kill the child), and stop the emitter.
- [ ] **Step 1: Write tests** (pure parts):
  - `transport_cmd_maps_to_engine_command` (each variant);
  - `transport_cmd_deserializes_from_ui_json`;
  - `loop_seconds_to_frames_roundtrip`.
- [ ] **Steps 2–4:** fail → implement → pass. `npm --prefix app run build` still builds.
- [ ] **Step 5: Commit** `feat(app): song open, transport commands and live events`.

---

### Task 7: UI — header, transport, analysis progress

**Files:** Create `app/src/lib/api.ts`, `Header.svelte`, `Transport.svelte`. Modify `App.svelte`.

- `api.ts` holds typed wrappers:
  - `openSong(path)`, `transport(cmd)`;
  - `onPosition(cb)`, `onAnalysisProgress(cb)`, `onAnalysisUpdated(cb)`, `onTracksChanged(cb)`;
  - types `SongView`, `TracksInfo`, `Analysis` (loose), `TransportCmd`.
- **Header:**
  - an "Open song…" button, using the dialog plugin with audio filters `mp3 wav ogg flac m4a aac`;
  - "Artist – Title (year)", from identify if present, else tags, else the file name;
  - `tempo_bpm` BPM, the tuning as `+15¢` (sign always shown), and the device (cuda/cpu);
  - a per-step progress list (tags, identify, tuning, beats, separate, chords). Each shows ✓, an error message (red), "skipped: reason", or a percentage bar while running.
- **Transport:**
  - buttons ▶/❚❚ (toggle), ■ stop, ◀◀ (seek 0), and ⇆ reverse toggle;
  - a speed slider 0.25–1.5, step 0.05, showing `0.75×`;
  - the position as `bar.beat` (from downbeats/beats when present) plus `mm:ss.s`;
  - a loop readout with a ✕ clear button.
- Dark theme with simple CSS, no UI library.
- [ ] **Step 1:** Implement, then run `npm --prefix app run check` and `npm --prefix app run build` (both pass) and `task app:check`.
- [ ] **Step 2: Commit** `feat(ui): header, transport and analysis progress`.

---

### Task 8: UI — timeline, lanes, loop, shortcuts

**Files:** Create `app/src/lib/Timeline.svelte`. Modify `App.svelte`.

- **Canvas timeline** covering the whole song (no zoom in 3a; `// shortcut: no zoom` comment):
  - **Ruler:** bar numbers at downbeats, with beat ticks.
  - **Chord lane:** a label box per chord, with N shown as blank. While chords is not done it shows "analyzing…", or the error.
  - **Track lanes:** one per track, each with a waveform from `peaks` and a left control strip:
    - name;
    - [M] and [S] toggles;
    - a volume slider 0–2 (default 1).
  - **Overlays:** the playhead from `position` events, and the loop region shaded.
- **Seeking:** click on the ruler or a lane to seek.
- **Looping:** drag to select a loop. It snaps to downbeats when available; holding Alt turns snapping off. Releasing sends `loop`. Pressing L toggles the loop (clear, or restore the last one).
- **Keyboard:** Space toggles play/pause, `[` and `]` change speed by ∓0.05, and Home seeks to 0. Ignore shortcuts while focus is in an input.
- When `tracks-changed` arrives, the lanes re-render with the new names and peaks, keeping the M/S/volume state from the session.
- [ ] **Step 1:** Implement, then `npm --prefix app run check` and `build` pass, and `task app:check` passes.
- [ ] **Step 2: Commit** `feat(ui): timeline with bars, chords, waveforms, loop and shortcuts`.

---

### Task 9: Engine smoothness (plan 1 carry-over)

**Files:** Modify `crates/engine/src/{renderer.rs,transport.rs,mixer.rs,lib.rs}` and tests.

These are the items the plan-1 final review deferred to plan 3, which matter as soon as a person uses the UI:
- **I1b, loop-entry fade:** fade the loop's leading edge only after a real wrap. Add a `wrapped` flag to Transport. The trailing edge always fades. Entering a loop from outside it no longer clicks.
- **I2, declick:** apply a 5 ms ramp to 0 before Pause, Stop and Seek take effect, and a ramp up after Play or Seek. The renderer applies it per frame inside `render`, with no allocation.
- **I3, smooth speed changes:** don't reset the stretcher on SetSpeed. Reset only on leaving or entering 1.0×. On Seek and SetDirection at speed ≠ 1, pre-roll with `Stretch::seek` (signalsmith-stretch src/lib.rs:130) so there's no ~0.1 s of silence.
- **M3, gain ramps:** gain ramps last a fixed ~5 ms (in frames at the sample rate) carried across blocks, not one block.
- **M5, crate visibility:** Mixer, Transport, Stretcher, `loop_edge_gain`, `LOOP_FADE_MS` and `LoopError` become `pub(crate)`. Only `Renderer`, `Engine`, `decode_file`, `AudioBuffer`, the command types and `default_output_sample_rate` stay public. Fix any test that used them through the crate root by moving it into an in-crate test module.

- [ ] **Step 1: Write tests** (offline renderer):
  - `entering_loop_from_outside_has_no_fade_dip`;
  - `pause_ramps_to_zero_within_5ms`;
  - `seek_has_no_step_discontinuity` (max sample-to-sample jump below a threshold around the seek point);
  - `speed_change_produces_no_silence_gap` (RMS of each 10 ms window after a 0.75→0.8 change > 0.1 on a sine);
  - `gain_ramp_spans_5ms_across_small_blocks` (64-frame blocks).
- [ ] **Steps 2–4:** fail → implement → `task check` and `task test:device` pass. The engine stays allocation-free in `render`.
- [ ] **Step 5: Commit** `fix(engine): declick transport and smooth speed changes`.

---

### User validation (after Task 9)

Before you start: `task analysis:setup` has run once (uv, ffmpeg and the analysis env are in place). Plug in your headphones **before** launching. The app does not follow a default-device change while it runs.

1. `task run`. The first run installs npm packages and compiles, which takes a few minutes. The mutor window opens.
2. Click **Open song…** and pick a song you know.
   - The file name shows and the full mix plays with ▶ as soon as it is decoded.
   - About 10–30 s later (the worker loads its models), the header shows title/artist from the tags, plus tuning and BPM, and the bar ruler appears. Identify shows "skipped: no AcoustID key" unless `MUTOR_ACOUSTID_KEY` is set.
   - The step list then shows separate and chords progressing. When the stems finish, six lanes replace "Mix" while it keeps playing. Expect a short gap of about 0.1 s, but no click. Speed, loop and direction carry over. Mute/solo/volume set on "Mix" reset.
   - Chords fill in about 30 s after the stems.
3. Practice:
   - drag over a few bars to loop them (the loop snaps to bars; hold Alt for a free loop);
   - set speed to 0.75× (the slider applies on release);
   - mute Guitar (M) and solo/unsolo others;
   - click the timeline first, then press Space, `[` and `]`, and L. Shortcuts are ignored while a slider has focus.

   Listen for clicks or gaps when pausing, seeking, looping and changing speed, both at 1.0× and at 0.75×.
4. Close the app, run `task run` again and open the same song. It opens with no new analysis, and your mutes, volumes, speed and loop are restored. The position starts at 0 and the direction is forward, by design. A step that failed before runs again.
5. Check Task Manager: no `python` or `uv` process stays alive after closing mutor.

## Outcome (2026-12-18)

All 9 tasks are done, each reviewed, plus one whole-branch review on Opus and its fix wave (commits 6ebaf9a..210c13b). `task check` is green. The app was smoke-launched with `task run` (window up after ~46 s of incremental build, no panics, clean exit, no stray processes); no song was opened in that smoke test.

Measured: the engine declick holds every transport command at the sine's natural step (max 0.029) at 0.25×, 0.75× and 1.0×, including speed changes across 1.0×, and under a 400-command random storm.

Carry-over to the next plan:
- Playhead latency compensation in the chord lane (plan 1 carry-over, not scheduled in 3a).
- Following default-device changes and sample-rate changes without a restart.
- htdemucs_6s weights license is unverified (credited as likely CC BY-NC); confirm with the Demucs authors.
- Recording, sound check and monitoring (plan 4).
- Deferred minors judged OK by the final review: CSP for packaging; the `sleep` worker task hidden in production; missing stem files never regenerated; concurrent jobs on a small GPU; loop end can't snap to the song end; DPR change on monitor move; a restored loop on open doesn't seek into it; ~0.1 s skip/repeat under the fade when crossing 1.0×.
