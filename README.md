# mutor
A musical creation and practice app

## Commands

Requires Rust (MSVC toolchain), LLVM (`task setup`, requires scoop) and [Task](https://taskfile.dev). Python is managed by uv. Run `task --list` to see all tasks.

| Command | What it does |
| --- | --- |
| `task setup` | Install build prerequisites (LLVM/libclang, Chromaprint) with scoop |
| `task test` | Run all tests |
| `task test:device` | Run tests that need an audio device |
| `task lint` | Run clippy with warnings as errors |
| `task fmt` | Format all code |
| `task fmt:check` | Check code formatting |
| `task check` | Run format check, lint and tests (Rust and Python) |
| `task analysis:setup` | Install the Python analysis environment with uv (`uv sync`) |
| `task analysis:test` | Run the Python analysis tests (`uv run pytest -q`) |
| `task analysis:test:network` | Run the network tests (`uv run pytest -m network -q`); needs `MUTOR_ACOUSTID_KEY` set, otherwise they skip |
| `task analysis:worker` | Run the analysis worker: newline-delimited JSON requests on stdin, progress/result/error events on stdout (`uv run mutor-worker`) |
| `task analysis:lint` | Lint and format-check the Python analysis code (`ruff check` and `ruff format --check`) |
| `task engine:play -- <file>... [--speed X] [--loop START END] [--reverse] [--mute N] [--solo N]` | Play audio files through the engine, e.g. `task engine:play -- "C:\Music\song.mp3" --speed 0.75 --loop 30 45`. A `--loop` session runs until Ctrl+C |
