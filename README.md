# mutor
A musical creation and practice app

## Commands

Requires Rust (MSVC toolchain), LLVM (installed by `task setup`) and [Task](https://taskfile.dev). Run `task --list` to see all tasks.

| Command | What it does |
| --- | --- |
| `task setup` | Install build prerequisites (LLVM/libclang) with scoop |
| `task test` | Run all tests |
| `task test:device` | Run tests that need an audio device |
| `task lint` | Run clippy with warnings as errors |
| `task fmt` | Format all code |
| `task fmt:check` | Check code formatting |
| `task check` | Run format check, lint and tests |
