# mutor
A musical creation and practice app

## Commands

Requires Rust (MSVC toolchain), LLVM and FFmpeg (`task setup`, requires scoop) and [Task](https://taskfile.dev). Python is managed by uv. Node 24 / npm for the app. Run `task --list` to see all tasks.

| Command | What it does |
| --- | --- |
| `task setup` | Install build prerequisites (LLVM/libclang, Chromaprint, FFmpeg) with scoop |
| `task test` | Run all tests except the app's, which `task app:test` runs |
| `task test:device` | Run tests that need an audio device |
| `task lint` | Run clippy with warnings as errors |
| `task fmt` | Format all code |
| `task fmt:check` | Check code formatting |
| `task check` | Run format check, lint and tests (Rust, Python and app) |
| `task analysis:setup` | Install the Python analysis environment with uv (`uv sync`) |
| `task analysis:test` | Run the Python analysis tests (`uv run pytest -q`) |
| `task analysis:test:network` | Run the network tests (`uv run pytest -m network -q`); needs `MUTOR_ACOUSTID_KEY` set, otherwise they skip |
| `task analysis:worker` | Run the analysis worker: newline-delimited JSON requests on stdin, progress/result/error events on stdout (`uv run mutor-worker`) |
| `task analysis:run -- <file> <out_dir>` | Analyze a song end to end (tags, identify, tuning, beats, stems, chords) into `<out_dir>/analysis.json` and `<out_dir>/stems/`, e.g. `task analysis:run -- "C:\Music\song.mp3" "C:\Music\mutor-test"` |
| `task analysis:lint` | Lint and format-check the Python analysis code (`ruff check` and `ruff format --check`) |
| `task engine:play -- <file>... [--speed X] [--loop START END] [--reverse] [--mute N] [--solo N]` | Play audio files through the engine, e.g. `task engine:play -- "C:\Music\song.mp3" --speed 0.75 --loop 30 45`. A `--loop` session runs until Ctrl+C |
| `task app:setup` | Install the app's npm dependencies (`npm install`); re-runs only when `app/package.json` or `app/package-lock.json` change |
| `task run` | Launch the mutor app (`npm run tauri dev`); installs npm dependencies first when they are missing or out of date |
| `task app:check` | Lint the app: `cargo clippy -p mutor-app` and `svelte-check` |
| `task app:test` | Run the app's Rust tests and UI self-checks (`cargo test -p mutor-app`, `npm --prefix app run test`) |
| `task app:test:device` | Run the app's audio device tests: player thread on the default output (`cargo test -p mutor-app -- --ignored device`) |
| `task app:test:slow` | Run the app's slow tests: full analysis pipeline on the worker, no audio device (`cargo test -p mutor-app -- --ignored job::`) |
