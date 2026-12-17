# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

mutor is a desktop practice studio for musicians (Windows first): it splits a song into instrument tracks, detects beats/chords, and lets you loop, slow down, mute tracks and record takes. Design: @docs/superpowers/specs/2026-12-17-mutor-practice-studio-design.md

## Stack
- `crates/engine/` — Rust real-time audio engine (cpal/WASAPI). Never allocate, lock, log or do I/O in the audio callback; talk to it only through lock-free queues.
- `app/` — Tauri v2 app: Rust backend in `app/src-tauri/`, Svelte + TypeScript UI in `app/src/`.
- `analysis/` — Python worker (uv-managed), runs as a child process speaking newline-delimited JSON over stdin/stdout.
- The project is open source (Apache-2.0) forever: no GPL code linked into the app. Non-commercial model weights/services are allowed but must be credited in `ATTRIBUTIONS.md`.

## Commands
- Every project command (build, test, run, lint, setup) must be a task in `Taskfile.yml` (go-task v3) and documented in `README.md`. When you add or change a command, update both in the same change. Run commands via `task <name>`.

## Git
- Commit directly to `main`; no feature branches or PRs.
- Use Conventional Commits (`feat:`, `fix:`, `chore:`, `docs:`, `refactor:`, `test:`).
