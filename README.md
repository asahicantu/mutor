# mutor
A musical creation and practice app

## Commands

Requires Rust (MSVC toolchain), LLVM (`task setup`, requires scoop) and [Task](https://taskfile.dev). Run `task --list` to see all tasks.

| Command | What it does |
| --- | --- |
| `task setup` | Install build prerequisites (LLVM/libclang) with scoop |
| `task test` | Run all tests |
| `task test:device` | Run tests that need an audio device |
| `task lint` | Run clippy with warnings as errors |
| `task fmt` | Format all code |
| `task fmt:check` | Check code formatting |
| `task check` | Run format check, lint and tests |
| `task engine:play -- <file>... [--speed X] [--loop START END] [--reverse] [--mute N] [--solo N]` | Play audio files through the engine, e.g. `task engine:play -- "C:\Music\song.mp3" --speed 0.75 --loop 30 45`. A `--loop` session runs until Ctrl+C |
