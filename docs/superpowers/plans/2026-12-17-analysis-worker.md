# Analysis Worker Implementation Plan (plan 2 of 4)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Python worker `mutor_analysis` that takes one song file and produces its tags, online identification, six separated stems, beat/bar grid and tempo, tuning offset and chord timeline. It speaks newline-delimited JSON over stdin/stdout, and a `task analysis:run` command lets the user try it on a real song.

**Architecture:** One package with one module per analysis step. Each step is a plain function `run(params, progress) -> dict`, so it is testable without the protocol. A small protocol module reads requests and writes progress, result and error events. The worker loop dispatches by task name. A CLI runs the full pipeline in the spec's order and writes `analysis.json` plus `stems/*.wav`. Plan 3's Rust job runner will call the same worker tasks one by one.

**Tech Stack:** Python (version pinned in Task 1, 3.11 or 3.12), uv, PyTorch with CUDA 12.x, demucs 4.1 (`htdemucs_6s`), beat_this (CPJKU, from git), madmom (from git, for chords), librosa, tinytag, pyacoustid with Chromaprint `fpcalc`, musicbrainzngs, soundfile, numpy, pytest.

**Spec:** `docs/superpowers/specs/2026-12-17-mutor-practice-studio-design.md` (§5.3 is this plan; §6 defines the files written).

**Not in this plan:** take cleanup / noise reduction (plan 4, which owns the sound check), and the Rust job runner and session store (plan 3).

## Global Constraints

- License: any open-source or free-to-use dependency is allowed, including GPL and non-commercial (madmom models, AcoustID). Every new direct dependency gets a line in `ATTRIBUTIONS.md` (`name — license — url`).
- Every project command is a task in `Taskfile.yml` and a row in the README "Commands" table, added in the task that introduces it. Python commands run through `uv run` inside `analysis/`.
- The worker must never crash on bad input. Any exception inside a task becomes an `error` event for that request, and the worker keeps serving.
- stdout carries only protocol lines. Library noise (tqdm, warnings, prints) goes to stderr.
- GPU: use CUDA when `torch.cuda.is_available()`, otherwise CPU. Never require a GPU.
- Network steps (identify) fail soft. With no network or no AcoustID key, they return `{"skipped": "<reason>"}`, never an error.
- Stems: `vocals, drums, bass, guitar, piano, other` as 32-bit float WAV at the source rate (44.1 kHz for htdemucs).
- Keep it minimal: no options, plugins or abstractions beyond each task.
- Commits: Conventional Commits, straight to `main`, ending with the Co-Authored-By line from the implementer's own harness.
- Verification for every task: `task analysis:test` passes (pytest) and `task analysis:lint` is clean (ruff check + ruff format --check).

## Review Focus

1. **A song file that isn't music, is silent, or is 3 seconds long** must give a clean `error`, or sane empty results (no beats, no chords), never a crash or hang. Tasks 4–8.
2. **Pipeline order and partial results:** the studio opens once tags, tuning and beats are written, before stems exist. `analysis.json` must be valid and updated after every step. Task 9.
3. **stdout pollution:** tqdm progress bars from demucs or beat_this on stdout would break the protocol. Task 2 (guard) and Tasks 6–7 (tests).
4. **Long songs on CPU:** separation must report progress at least every ~5% so the UI isn't frozen. Task 7.
5. **Chords run on bass+guitar+piano+other** (vocals and drums excluded), and chord times line up with the original song's timeline. Task 8.

---

## File structure

```
analysis/pyproject.toml                  uv project, pinned deps, ruff + pytest config
analysis/uv.lock
analysis/src/mutor_analysis/__init__.py
analysis/src/mutor_analysis/protocol.py  read_requests(), Emitter (progress/result/error), stdout guard
analysis/src/mutor_analysis/worker.py    main(): loop + dispatch table
analysis/src/mutor_analysis/audio.py     load_mono(path, sr) / load_stereo(path) helpers shared by steps
analysis/src/mutor_analysis/steps/tags.py
analysis/src/mutor_analysis/steps/tuning.py
analysis/src/mutor_analysis/steps/beats.py
analysis/src/mutor_analysis/steps/separate.py
analysis/src/mutor_analysis/steps/chords.py
analysis/src/mutor_analysis/steps/identify.py
analysis/src/mutor_analysis/cli.py       `analyze <file> <outdir>`: full pipeline, writes analysis.json + stems
analysis/tests/conftest.py               synthetic fixtures (click track, chord progression, tagged file, silence)
analysis/tests/test_*.py
```

Protocol (one JSON object per line):
- request: `{"id": "<str>", "task": "<name>", "params": {...}}`
- progress: `{"id": "...", "type": "progress", "progress": 0.0–1.0, "message": "<str>"}`
- result: `{"id": "...", "type": "result", "data": {...}}`
- error: `{"id": "...", "type": "error", "error": "<str>"}`

Task names: `ping`, `tags`, `tuning`, `beats`, `separate`, `chords`, `identify`.

---

### Task 1: Python project and dependency proof

**Files:** Create `analysis/pyproject.toml`, `analysis/src/mutor_analysis/__init__.py`, `analysis/tests/test_env.py`. Modify `Taskfile.yml`, `README.md`, `ATTRIBUTIONS.md`, `.gitignore` (`analysis/.venv/`).

This is the riskiest task: the libraries have to install together on Windows. demucs needs torch and torchaudio versions it supports, and madmom on PyPI (0.16.1) is too old for modern Python, so install it from git. Find a working set, pin it, and record what you tried.

- [ ] **Step 1:** Create the uv project (src layout, package `mutor_analysis`). Pin `requires-python` to the newest of 3.12 / 3.11 where every dependency installs. Dependencies:
  - torch and torchaudio from the PyTorch CUDA 12.x index, configured in `[tool.uv.sources]`/`[[tool.uv.index]]`;
  - demucs 4.1;
  - beat_this, from `git+https://github.com/CPJKU/beat_this`;
  - madmom, from `git+https://github.com/CPJKU/madmom`;
  - librosa, tinytag, pyacoustid, musicbrainzngs, soundfile, numpy.

  Dev dependencies: pytest, ruff.
- [ ] **Step 2: Write `tests/test_env.py`:** `test_imports` imports every dependency above. `test_torch_device` asserts `torch.cuda.is_available()` is a bool, and prints the device name to stderr.
- [ ] **Step 3: Taskfile + README.** Add these tasks, each with a `desc`:
  - `analysis:setup` → `uv sync` (dir `analysis`)
  - `analysis:test` → `uv run pytest -q` (dir `analysis`)
  - `analysis:lint` → `uv run ruff check . && uv run ruff format --check .` (dir `analysis`)

  Extend `check` so it also runs `analysis:lint` and `analysis:test`. Extend `setup` with `scoop install chromaprint`, which provides `fpcalc` for Task 6. Add the README rows, and a requirements note: "Python is managed by uv".
- [ ] **Step 4:** Run `task analysis:setup`, then `task analysis:test`. Expected: both pass. On this machine (Quadro RTX 4000), CUDA should report True.
- [ ] **Step 5: If a dependency won't install,** try at most two pinned alternatives. For madmom, if it can't install at all, stop and report BLOCKED with the errors: the controller picks the chord fallback with the user. Record every attempt and the final pins in the report.
- [ ] **Step 6:** Add `ATTRIBUTIONS.md` lines: PyTorch BSD-3, demucs MIT, beat_this MIT, madmom BSD code + CC BY-NC-SA models, librosa ISC, tinytag MIT, pyacoustid MIT, Chromaprint LGPL-2.1, musicbrainzngs BSD-2, soundfile BSD-3, numpy BSD-3.
- [ ] **Step 7: Commit** `chore(analysis): python project with pinned analysis dependencies`.

---

### Task 2: Protocol and worker loop

**Files:** Create `protocol.py`, `worker.py`, `tests/test_protocol.py`. Modify `pyproject.toml` (`[project.scripts] mutor-worker = "mutor_analysis.worker:main"`).

**Interfaces:**
- `class Emitter`: `__init__(self, out: TextIO)`; `progress(self, req_id: str, value: float, message: str = "")` (value clamped to 0..1); `result(self, req_id: str, data: dict)`; `error(self, req_id: str, message: str)`. Each writes one JSON line and flushes.
- `def read_requests(inp: TextIO) -> Iterator[dict]`: one dict per non-empty line. A malformed line yields `{"id": None, "task": None, "error": "<parse error>"}`, which the loop answers with an error event.
- `def redirect_stdout_to_stderr() -> TextIO`: returns the real stdout for the Emitter and points `sys.stdout` at stderr, so stray prints and tqdm can't pollute the protocol.
- `worker.main()`: calls `redirect_stdout_to_stderr`, then for each request looks up `STEPS[task]` (a dict name → `run(params, progress)`), where `progress(value, message)` is bound to the request id. On success it emits the result. On any exception it emits an error (`f"{type(e).__name__}: {e}"`) and continues. An unknown task is an error. EOF exits with code 0.
- `STEPS` starts with `ping` → `lambda params, progress: {"pong": True}`. Later tasks add their steps.

- [ ] **Step 1: Write tests:**
  - `test_emitter_writes_one_json_line_each`;
  - `test_progress_is_clamped` (1.7 → 1.0);
  - `test_malformed_line_gives_error_and_continues`, which feeds `garbage\n{"id":"1","task":"ping","params":{}}\n` through `main` with patched stdin/stdout and expects an error event with id null, then a result `{"pong": true}`;
  - `test_unknown_task_is_error`;
  - `test_exception_in_step_is_error_and_loop_continues`, using a temporary STEPS entry that raises;
  - `test_worker_subprocess_round_trip`, which starts `uv run mutor-worker` as a subprocess, sends ping, reads exactly one line, and closes stdin; the exit code is 0.
- [ ] **Step 2:** Run `task analysis:test`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `task analysis:test` and `task analysis:lint`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(analysis): ndjson protocol and worker loop`.

---

### Task 3: Shared audio loading and test fixtures

**Files:** Create `audio.py`, `tests/conftest.py`, `tests/test_audio.py`.

**Interfaces:**
- `def load_mono(path: str, sr: int | None = None) -> tuple[np.ndarray, int]`: float32 mono, resampled if `sr` is given (librosa).
- `def load_stereo(path: str) -> tuple[np.ndarray, int]`: float32 array of shape (2, n) at the native rate; mono is duplicated.
- Both raise `ValueError("no audio in <path>")` for a zero-length file.
- Fixtures (pytest, written to `tmp_path`, 44.1 kHz WAV via soundfile):
  - `click_track_120`: 8 s; 1 kHz 10 ms clicks every 0.5 s, accented (louder) every 4th click;
  - `chord_progression`: 4 chords of 2 s each (C, G, Am, F), each a sum of triad sines plus octave doublings, amplitude 0.3;
  - `silence_3s`;
  - `not_audio` (a .wav file containing text);
  - `tagged_song`: the chord progression saved as FLAC, with tags artist "Test Artist", title "Test Song", date "1999", genre "Rock", written by mutagen as a dev dependency.

- [ ] **Step 1: Write tests:** `test_load_mono_resamples` (frames ≈ secs × sr), `test_load_stereo_duplicates_mono`, `test_load_rejects_empty`, and one sanity test per fixture (duration and channels).
- [ ] **Step 2–4:** fail → implement → `task analysis:test` + `task analysis:lint` pass.
- [ ] **Step 5: Commit** `feat(analysis): shared audio loading and synthetic fixtures`.

---

### Task 4: Tags and tuning steps

**Files:** Create `steps/tags.py`, `steps/tuning.py`, `tests/test_tags.py`, `tests/test_tuning.py`. Modify `worker.py` (register both).

**Interfaces:**
- `tags.run(params: {"path": str}, progress) -> {"artist", "title", "album", "year", "genre", "duration_s"}`. A missing tag is `null`. `year` is the 4-digit int parsed from any date string, or null.
- `tuning.run(params: {"path": str}, progress) -> {"cents": float}`: `librosa.estimate_tuning` on the mono mix at 22.05 kHz, × 100, rounded to 1 decimal. Silent audio gives `{"cents": 0.0}`.

- [ ] **Step 1: Write tests:**
  - `test_tags_reads_fixture` gives artist "Test Artist", title "Test Song", year 1999, genre "Rock", and duration ≈ 8.0;
  - `test_tags_untagged_wav_gives_nulls`;
  - `test_tuning_detects_sharp` uses the chord fixture regenerated at A = 446 Hz (about +23 cents), and expects cents within 15..31;
  - `test_tuning_in_tune_is_near_zero` expects |cents| < 8;
  - `test_tuning_silence_is_zero`;
  - `test_worker_dispatches_tags` sends a request through `main`.
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(analysis): tags and tuning steps`.

---

### Task 5: Beats step

**Files:** Create `steps/beats.py`, `tests/test_beats.py`. Modify `worker.py`.

**Interfaces:**
- `beats.run(params: {"path": str}, progress) -> {"beats": [float], "downbeats": [float], "tempo_bpm": float | null}`. Times are in seconds, rounded to 3 decimals. `tempo_bpm` is 60 / median inter-beat interval, rounded to 1 decimal, or null with fewer than 2 beats. It uses beat_this's file-to-beats inference (check its API in the installed package), on CUDA when available. It emits progress 0.0 at start and 1.0 at end.
- The model is loaded once per worker process (a module-level cache), not per request.

- [ ] **Step 1: Write tests:**
  - `test_click_track_tempo` gives tempo_bpm within 118..122;
  - `test_click_track_beat_count` gives 14..17 beats for 8 s;
  - `test_downbeats_subset_of_beats` (each downbeat is within 0.05 s of some beat);
  - `test_silence_gives_empty` (beats == [] and tempo null, or tempo of a non-musical result, without crashing; assert no exception and `len(beats) < 3`);
  - `test_no_stdout_pollution`: run the step inside `main` with captured stdout, and assert every stdout line parses as JSON.
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(analysis): beat and downbeat detection`.

---

### Task 6: Identify step (offline-safe)

**Files:** Create `steps/identify.py`, `tests/test_identify.py`. Modify `worker.py`.

**Interfaces:**
- `identify.run(params: {"path": str}, progress) -> {...}`.
  - It reads the AcoustID key from env `MUTOR_ACOUSTID_KEY`. If missing, it returns `{"skipped": "no AcoustID key"}`.
  - It finds `fpcalc` on PATH. If missing, it returns `{"skipped": "fpcalc not found"}`.
  - It fingerprints with `acoustid.fingerprint_file`, looks up with `acoustid.lookup(key, fp, duration, meta="recordings")`, and takes the best-scoring recording (score ≥ 0.5).
  - It fetches the recording from MusicBrainz with `musicbrainzngs.get_recording_by_id(id, includes=["artists", "releases", "tags"])`. The user agent is set once with `musicbrainzngs.set_useragent("mutor", "0.1")` and **no contact** (the user's decision: send no personal or repo info).
  - It returns `{"mbid", "artist", "title", "year", "genres": [str], "score"}`, where year is the earliest release year.
  - Any network or service error, or no match, returns `{"skipped": "<reason>"}`. A 10 s timeout applies to each network call.
- `Taskfile.yml`: pass `MUTOR_ACOUSTID_KEY` through (it's read from the user environment; never committed).

- [ ] **Step 1: Write tests** (no network: monkeypatch `acoustid.lookup`, `acoustid.fingerprint_file` and `musicbrainzngs.get_recording_by_id`):
  - `test_no_key_skips`;
  - `test_no_fpcalc_skips`;
  - `test_match_returns_metadata` (canned lookup and MB responses → expected dict);
  - `test_low_score_skips`;
  - `test_network_error_skips`.

  Plus one `@pytest.mark.network` test, `test_real_lookup_smoke`, deselected by default (`-m "not network"` in the pytest config), and a task `analysis:test:network` that runs it.
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(analysis): acoustid and musicbrainz identification`.

---

### Task 7: Separate step (stems)

**Files:** Create `steps/separate.py`, `tests/test_separate.py`. Modify `worker.py`.

**Interfaces:**
- `separate.run(params: {"path": str, "out_dir": str}, progress) -> {"stems": {"vocals": path, "drums": path, "bass": path, "guitar": path, "piano": path, "other": path}, "sample_rate": int, "device": "cuda" | "cpu"}`.
  - It uses demucs 4.1's Python API with model `htdemucs_6s`, on CUDA if available.
  - Progress is reported at least every 5% of the audio, using demucs's segment callback (check the installed API). If there is no callback, process in chunks yourself.
  - It writes 32-bit float WAVs named `<stem>.wav` in `out_dir`, creating the folder.
  - The model is cached per process.
  - Model weights download on first use into demucs's cache. Download progress goes to stderr, not stdout.
- Stems sum back to approximately the mix (demucs property).

- [ ] **Step 1: Write tests:**
  - `test_writes_six_stems` (chord fixture → 6 files exist, each with the mix's length ± 1 frame at the reported sample rate);
  - `test_stems_sum_close_to_mix` (correlation of sum vs mix > 0.9);
  - `test_progress_reported_often` (record progress calls: ≥ 5 calls, monotonic, last == 1.0);
  - `test_no_stdout_pollution`;
  - `test_not_audio_is_error` (via `main`: an error event, then the loop continues).

  Mark the module `@pytest.mark.slow` if it takes more than 60 s on CPU. GPU is expected here.
- [ ] **Step 2–4:** fail → implement → pass. Record the separation time for the 8 s fixture on GPU in the report.
- [ ] **Step 5: Commit** `feat(analysis): stem separation with demucs htdemucs_6s`.

---

### Task 8: Chords step

**Files:** Create `steps/chords.py`, `tests/test_chords.py`. Modify `worker.py`.

**Interfaces:**
- `chords.run(params: {"stems": {"bass": path, "guitar": path, "piano": path, "other": path}}, progress) -> {"chords": [{"start": float, "end": float, "label": str}]}`.
  - It sums the four stems (equal gain) into a temporary mono WAV, then runs madmom's CNN chord feature extractor and CRF chord recognizer (major/minor vocabulary).
  - Labels are normalized: madmom's `C:maj` becomes `C`, `A:min` becomes `Am`, and `N` (no chord) is kept as `N`.
  - Consecutive identical labels are merged. Times are seconds rounded to 3 decimals.
- If Task 1 reported madmom as uninstallable, this task's brief will name the controller's fallback instead.

- [ ] **Step 1: Write tests:**
  - `test_progression_labels`: write the chord fixture as the "piano" stem and silence for the others. Expect the sequence of non-N labels to contain C, G, Am, F in order, with each change time within 0.4 s of 2, 4 and 6 s.
  - `test_silence_is_no_chord`: all-silent stems give either [] or only N.
  - `test_labels_normalized`: no `:` in any label.
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5: Commit** `feat(analysis): chord recognition on accompaniment stems`.

---

### Task 9: `analyze` pipeline CLI and `task analysis:run`

**Files:** Create `cli.py`, `tests/test_cli.py`. Modify `pyproject.toml` (`[project.scripts] mutor-analyze = "mutor_analysis.cli:main"`), `Taskfile.yml`, `README.md`.

**Interfaces:**
- `mutor-analyze <file> <out_dir>`. The order follows spec §5.3: tags → identify → tuning → beats, then write `analysis.json` (the studio could open here), then separate → chords, writing `analysis.json` after each step.
- It prints human-readable progress lines to stderr (`[beats] 100%`). Each step's failure is recorded as `"<step>": {"error": "..."}` and the pipeline continues, except that chords is skipped if separate failed.
- `analysis.json` schema:
  - `schemaVersion: 1`;
  - `source: {path, sha256}`;
  - `tags`;
  - `identify`;
  - `tuning`;
  - `beats`;
  - `stems: {name: relative path}`;
  - `chords`;
  - `timings_s: {step: seconds}`.

  Writes are atomic: write a temp file, then `os.replace`.
- Exit code 0 if the file could be read at all. Exit 1 if the input is unreadable, in which case only `source` and the error are written.
- Task `analysis:run` → `uv run mutor-analyze {{.CLI_ARGS}}` (dir `analysis`). README row with the example `task analysis:run -- "C:\Music\song.mp3" "C:\Music\mutor-test"`.

- [ ] **Step 1: Write tests:**
  - `test_pipeline_on_fixture`: chord fixture → analysis.json has all keys, schemaVersion 1, 6 stems exist, and chords is non-empty;
  - `test_partial_json_before_stems`: patch separate to raise → analysis.json still has tags, tuning and beats, separate has an error, and chords is skipped;
  - `test_unreadable_input_exit_1`;
  - `test_json_is_valid_after_each_write`: patch the write function to parse every write.
- [ ] **Step 2–4:** fail → implement → pass.
- [ ] **Step 5: Smoke check:** `task analysis:run -- <a real song if present on the machine, else the chord fixture written to %TEMP%> %TEMP%\mutor-run`. Record the step timings in the report.
- [ ] **Step 6: Commit** `feat(analysis): analyze pipeline cli and analysis:run task`.

---

### User validation (after Task 9)

1. `task analysis:setup`, then `task check`: everything passes.
2. `task analysis:run -- "<a song you know>" "<an empty folder>"`. Open the folder:
   - `stems\` has 6 WAVs. Play `guitar.wav` and `vocals.wav`: is each one mostly that instrument?
   - In `analysis.json`, check that `tempo_bpm` matches the song, the first chords match what you'd play, and `tuning.cents` is near 0 for a standard-tuned song.
   - Check the bar lines: the `downbeats` in `analysis.json` should fall on the first beat of each bar. Count "1-2-3-4" along the song at a couple of timestamps and compare.
3. Listen to stems through the engine: `task engine:play -- "<folder>\stems\guitar.wav" "<folder>\stems\vocals.wav" "<folder>\stems\drums.wav" "<folder>\stems\bass.wav" "<folder>\stems\piano.wav" "<folder>\stems\other.wav" --mute 0`. You should hear the full song without its guitar.
4. Optional: with `MUTOR_ACOUSTID_KEY` set, `task analysis:test:network`, and check that `identify` in analysis.json names the right song.

---

## Outcome (2026-12-17, awaiting user validation)

Built in commits `cff8302..c566fdc`: 9 tasks, 3 task fix rounds and one final-review fix wave. `task analysis:test` reports 69 passed, plus 1 network test deselected by default.

Measured on the reference machine:
- **Chords on a 5-minute song:** 159 s before the fix wave, about 34 s after it, using parallel chunks on the CPU cores.
- **Separation of a 10-minute song:** about 36 s on the GPU.
- **Beats:** under 2 s.

### Decisions recorded
- **Every analysis step decodes its own audio through ffmpeg** (`audio.py`, 44.1 kHz). As a result:
  - the worker and the `mutor-analyze` CLI behave the same by construction;
  - m4a/AAC files work;
  - ffmpeg is a runtime requirement (`task setup`).
- **The Python project is restricted to win32** (spec v1 is Windows-only). It has to be re-resolved before macOS/Linux builds.
- **MusicBrainz user agent:** "mutor/0.1", with no contact. AcoustID stays skipped until the user sets `MUTOR_ACOUSTID_KEY`.
- **Downbeats on the synthetic click track are irregular.** beat_this was trained on music, so the bar grid is judged on real songs.

### Carried into plan 3 (must be addressed there)
- **Rust owns `analysis.json`**, and `cli.py` is a dev harness.
  - Add a contract test comparing the shape Rust writes with what `mutor-analyze` writes on the chord fixture.
  - Before persisting `schemaVersion: 1`, decide whether a skipped step reads `"chords": {"skipped": ...}` or the key is left out, and whether to flatten `chords.chords`.
- **Rust must drain the worker's stderr** (library noise and model-download bars go there on purpose), or the worker blocks when the pipe fills.
- **`os.replace` is safe with Rust readers,** because `File::open` shares delete. A reader without FILE_SHARE_DELETE would make the atomic write fail.
- **Credit the downloaded model weights** in `ATTRIBUTIONS.md`: htdemucs_6s and the beat_this checkpoint.
- **Test-helper duplication:** the `no_fd_redirect` fixture, the `uv run mutor-worker` runner and the `ANALYSIS` constant should move into conftest.py when those files are next touched.

### Accepted as is
- The model treats about the first and last second of a song as "no chord", which is edge padding.
- Demucs `shifts=1` makes separation slightly nondeterministic.
- CPU-only separation time is unmeasured; it belongs to the packaging plan.
- Missing request ids are answered with id null.
- The year regex accepts any 4-digit run.

See spec §12 for the research backlog on chord speed and adaptive analysis.
