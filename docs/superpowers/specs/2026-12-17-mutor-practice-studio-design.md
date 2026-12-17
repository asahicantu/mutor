# mutor — Practice Studio (v1) Design

Date: 2026-12-17
Status: draft for approval

## 1. Intent

mutor is a desktop practice studio for musicians who learn covers. The first user is a guitarist with a song file of a complex song. They want to:

1. open the file and have the app split it into instrument and voice tracks,
2. see what the song is made of (chords, beat/bar grid, the vocal line),
3. loop a hard section at any speed, muting or soloing tracks to hear or replace a part,
4. record their own take on top of the song and listen back to judge their progress.

Success for v1: the guitarist can go from "I have an mp3" to "I'm looping the solo at 70% speed with the original guitar muted, recording takes and comparing them by ear" in a single session, without audio glitches.

## 2. Goals, non-goals, anti-goals

**Goals (v1)**
- Open a local audio file (mp3, wav, ogg, flac, m4a/aac).
- Read embedded tags; identify the song online (artist, title, year, genre).
- Split the song into stems: vocals, drums, bass, guitar, piano, other.
- Detect tempo, beats and downbeats (bar grid), chords over time, and the song's tuning reference.
- Studio view: a transport (play, pause, stop, seek, rewind, reverse), speed control without pitch change, loop a selected region any number of times, and per-track mute/solo/volume.
- Sound check before recording (noise print, level, instrument profile, input delay, tuning check).
- Record takes as new tracks, aligned to the song, with non-destructive cleanup.
- Save and reopen a session; re-opening a song never re-runs analysis.

**Non-goals (later versions)**
- Lyrics (licensed content; needs a paid provider or manual paste).
- Note-level transcription / tab view.
- Melody editing and creative modification.
- Visual comparison and scoring of takes.
- Opening songs from the web, scanning local folders.
- macOS/Linux builds and mobile. The architecture must not prevent them, but v1 ships for Windows only.

**Anti-goals (would make v1 a failure even if features "work")**
- Clicks, dropouts or audible lag during playback, looping or recording.
- Modifying or deleting the user's original audio files.
- Drifting into a general-purpose DAW (no plugin hosting, no MIDI sequencing, no effects chains in v1).

## 3. Constraints

- Platform: Windows 10/11 desktop. Must also work CPU-only, and uses an NVIDIA GPU when one is present.
- Reference machine (the user's): Intel i9-10885H (8 cores/16 threads), 64 GB RAM, NVIDIA Quadro RTX 4000 Max-Q (8 GB VRAM), Realtek onboard audio with laptop mic. On this machine stem separation runs on the GPU in well under a minute.
- Input: the built-in laptop microphone is the primary v1 input. A USB audio interface must work by switching a setting.
- Listening while recording: headphones are required to hear yourself through the app. Without headphones, input monitoring is off and the player hears their instrument from the room (see §7.2).
- License: mutor is and will always be open source and free, never sold. Any open-source or free-to-use dependency is allowed, including GPL/LGPL code and non-commercial model weights or services (e.g. madmom chord models, AcoustID, the ASIO SDK under GPLv3). Pick the most capable option, not the most permissive one. Every third-party license is credited in `ATTRIBUTIONS.md`. mutor's own source stays Apache-2.0; once a GPL library is linked in, the distributed app as a whole is GPLv3.
- Code: modular, readable, no duplicated logic. Each part has one owner (see §5).

## 4. Approaches considered

| | Approach | Trade-off |
|---|---|---|
| **A (chosen)** | Rust audio engine + Tauri app with a TypeScript UI + Python analysis worker | Fast, has no garbage-collection pauses, and supports ASIO. The UI is quick to build. Three languages, each confined to one part. |
| B | C++/JUCE + Python worker | The most mature audio stack, but its UI is clunkier and a closed-source release needs a paid license. |
| C | Kotlin Compose Desktop + Python worker | Matches the earlier Kotlin plan, but Java audio has no ASIO and GC pauses risk clicks while recording. |

The user picked A. The split rests on one observation: the app does two kinds of work with opposite needs. **Real-time audio** (playback, looping, recording) needs low latency and must never block. **Analysis** (stem separation, chord and beat detection) runs once per song, takes about a minute, and the best tools for it are Python ML libraries. Each kind runs in the language that suits it.

## 5. Architecture

```
┌──────────────── Tauri app (one window) ─────────────────┐
│  UI  (TypeScript + Svelte)                              │
│   timeline · track lanes · chord lane · transport ·     │
│   sound-check wizard · settings                         │
│        ▲ events (position, meters)   │ commands         │
│        │                             ▼                  │
│  App backend (Rust, Tauri commands)                     │
│   session store · job runner · bridges UI ↔ engine      │
│        │                             │                  │
│        ▼                             ▼                  │
│  mutor-engine (Rust crate)     analysis worker (Python, │
│   real-time audio              child process, JSON over │
│                                stdin/stdout)            │
└─────────────────────────────────────────────────────────┘
```

### 5.1 Repository layout

```
Cargo.toml              workspace
crates/engine/          mutor-engine: audio I/O, decoding, mixer, transport, recorder
app/src-tauri/          Tauri backend: commands, session store, worker runner
app/src/                Svelte + TypeScript UI
analysis/               Python package `mutor_analysis` (uv-managed), CLI entry point
docs/                   specs and plans
```

### 5.2 mutor-engine (Rust) — owns everything real-time

- **Audio I/O:** `cpal`, WASAPI. Shared mode for playback only. Exclusive mode when input monitoring is on, to keep the input-to-headphones delay around 10 ms. Class-compliant USB interfaces (USB Audio Class 2.0) work through WASAPI with no extra driver. ASIO is not in v1: Steinberg's SDK is GPLv3 or proprietary, so it would be an optional, separately licensed build later.
- **Input monitoring:** when enabled, the engine routes the input straight to the output inside the same callback (a duplex stream), with an optional input-volume control. It never adds processing to this path.
- **Decoding:** `symphonia` (mp3, wav, ogg/vorbis, flac, aac/m4a). Stems are decoded fully into memory as 32-bit float at the device sample rate. A 5-minute song with 6 stems is about 700 MB; see the shortcut note below.
- **Mixer:** one gain per track plus mute/solo, mixed in the audio callback. Solo follows the usual studio rule: if any track is soloed, only soloed tracks play.
- **Transport:** play, pause, stop, seek, rewind, reverse, loop region (start/end in samples, repeats until cleared). Positions are in samples. The UI converts to bars and beats using the analysis grid.
- **Speed:** time-stretch without pitch change, 0.25×–1.5×, through a permissively licensed stretcher (Signalsmith Stretch, MIT). Reverse is applied before the stretch.
- **Recorder:** captures the input to a 32-bit float WAV (`hound`) while playing, and stores the song position where recording started.
- **Real-time rules:** no allocation, locks, I/O or logging in the audio callback. The UI and backend talk to the callback only through lock-free queues (`rtrb`). Position and meter updates go out at about 30 Hz.

> shortcut: stems held fully in RAM (~700 MB for a long song, fine on the 64 GB reference machine); upgrade to streaming from disk if 8 GB machines become a target.

### 5.3 Analysis worker (Python) — owns everything that runs once per song

A separate process started by the app backend. One request at a time, using newline-delimited JSON: the request goes in on stdin, progress events and the result come out on stdout. A crash in the worker must never take down the app.

| Task | Tool (initial pick) | Output |
|---|---|---|
| Tags | `tinytag` (MIT) | artist, title, album, year, genre if embedded |
| Identification | Chromaprint (`fpcalc`, LGPL, shipped as a separate executable) → AcoustID → MusicBrainz | MusicBrainz recording id, artist, title, year, genres |
| Stems | Demucs `htdemucs_6s` | vocals, drums, bass, guitar, piano, other (WAV) |
| Beats / tempo / bars | `beat_this` (MIT) | beat and downbeat times, tempo estimate |
| Chords | chosen by builder (see §8) | list of (start, end, chord label) |
| Tuning | `librosa.estimate_tuning` on the mix | offset in cents from A440 (e.g. "+15¢", or a song recorded at A432). It does not name guitar tunings like "E♭ standard": that can't be detected reliably from a mix. |
| Take cleanup | `noisereduce` with the sound-check noise print, plus a per-instrument band filter | cleaned WAV alongside the raw take |

Models are downloaded on first run with a visible progress bar, not bundled in the installer. The installer ships the CPU build of PyTorch (~200 MB). If an NVIDIA GPU is detected, the app offers to download the CUDA build (~2.5 GB). Analysis runs on CUDA when available, otherwise on CPU. Every step reports progress, so the UI can show "Separating stems… 42%".

**Order of work, so the studio is usable early:** tags and identification first, then tuning, beats and the original mix's waveform. The studio opens at this point with the full mix playable. Stem separation runs next (seconds to a minute on GPU, 5–10 minutes on CPU), and each stem's lane fills in as it's ready. Chords run last because they use the stems. Until then the chord lane shows "analyzing…".

The AcoustID client key is an app-level key stored in the backend config. If online lookup fails or there is no network, analysis continues with tags only.

### 5.4 App backend (Rust, Tauri) — owns sessions and coordination

- Starts and supervises the worker and turns its progress into UI events.
- Loads stems into the engine and forwards transport commands.
- Owns the session store (below). The UI never touches files directly.

### 5.5 UI (Svelte + TypeScript)

```
┌ Song: Artist – Title (1994) · 92 BPM · E♭ standard ─────────────┐
│ ▶ ❚❚ ■  ◀◀ ⇆   speed [0.75x]   loop [bar 41 → 48] ↻           │
│ Bars     |41     |42     |43     |44     |                     │
│ Chords   | Am    | F     | C     | G     |                     │
│ Vocals   [M][S] ▁▃▅▇▅▃▁▃▅▇                                      │
│ Guitar   [M][S] ▃▅▇▅▃▅▇▅▃▅                                      │
│ Bass     [M][S] ▅▅▃▃▅▅▃▃▅▅                                      │
│ Drums    [M][S] ▇▁▇▁▇▁▇▁▇▁                                      │
│ Piano    [M][S]                                                 │
│ Other    [M][S] ▁▁▃▁▁▃▁▁▃▁                                      │
│ Take 3 ● [M][S] ▃▅▇▅▃▅▇▅   (raw | cleaned)                      │
└──────────────────────────────────────────────────────────────────┘
```

- Waveforms are drawn on a canvas from peak data the backend computes once per stem and caches.
- Loop regions are chosen by dragging on the timeline. They snap to bars by default; holding a modifier key turns snapping off.
- Keyboard: space = play/pause, L = toggle loop, [ / ] = speed down/up, R = record.

## 6. Sessions and storage

- Library root: `%USERPROFILE%\Music\mutor\`. Each song gets a folder named after the SHA-256 of the source file's contents:
  ```
  <hash>/
    session.json     source path, metadata, track settings, loop, speed, takes list
    analysis.json    beats, downbeats, tempo, chords, tuning
    stems/*.wav
    peaks/*.bin
    takes/<n>-raw.wav, <n>-clean.wav
  ```
- The original file is only read, never moved or modified (an anti-goal). Opening the same file again finds its folder by hash and skips analysis.
- `session.json` and `analysis.json` carry a `schemaVersion` so later versions can migrate them.

## 7. Recording flow

### 7.1 Sound check (per instrument, ~15 s, results saved and reused)

1. **Quiet (2 s):** records the room's noise print. This sets the noise gate threshold and is the profile for later noise reduction.
2. **Play/sing (10 s):** sets the input level (warns about clipping or a too-quiet signal) and the instrument's frequency range for the band filter (starting from preset ranges for voice, guitar, piano and trumpet).
3. **Click test (2 s):** measures input delay by playing a click and detecting it at the input. Since recording uses headphones, the click test asks the user to hold the headphones next to the microphone, or to play it through speakers this one time. If no click is detected, the app falls back to the delay the driver reports, and the user can adjust it with a manual offset slider.
4. **Tuning:** for pitched instruments, a tuner view shows each note the user plays against the song's reference pitch (A440 plus the song's cents offset). The user picks their own guitar tuning (standard, E♭ standard, drop D…); the app doesn't guess it.

The sound check is offered on first record, when the input device or instrument changes, and from a button at any time.

### 7.2 Taking a recording

- **Hearing yourself (input monitoring):** a "Hear myself" toggle on the record panel.
  - It can be turned on only when the user confirms headphones. The backend checks the output device form factor Windows reports and pre-fills the answer, but a Realtek combo jack often reports "speakers", so the user confirms rather than being blocked.
  - Without headphones, monitoring stays off and the user hears their instrument from the room. The song still plays, and the app warns that the mic will pick it up in the take.
  - An electric guitar into a USB interface needs monitoring on (or the interface's own direct-monitor knob) to be heard at all. The record panel says so when an interface is selected.
- Recording works with or without an active loop. With a loop, each pass is saved as its own take.
- Takes are shifted by the measured input delay so they line up with the song.
- Recording is always at 1.0× speed. Recording while slowed down is out of v1 because the take would then need to be stretched back up.
- After a take, the worker produces a cleaned version. The raw take is always kept, and the user can switch a take between raw and cleaned.
- Takes are regular tracks (mute/solo/volume), so listening back against the original guitar stem is just muting and soloing.

## 8. Left to the builder

- **Chord recognition library.** Requirements: works offline, outputs at least major/minor chords with time stamps (7ths a plus), and runs in under a minute on CPU for a 5-minute song. Code must be Apache-compatible; non-commercial model weights are fine (§3). madmom's deep chord model is the expected candidate, but madmom is poorly maintained on recent Python/NumPy, so verify it installs or pick an alternative. Run it on the mix minus vocals and drums (from the stems), which should improve accuracy.
- **Python version** for the worker: whichever recent version PyTorch, Demucs and the chord library all support, pinned with uv. Don't assume the machine's 3.13.
- Exact message schema of the worker protocol (newline-delimited JSON, with request id, progress and result/error).
- Python packaging for the installer (embedded Python managed by uv, or PyInstaller), as long as the user does not install Python themselves.
- UI component styling.
- How to handle files with a sample rate different from the output device's (resample on load is the expected answer).

## 9. Testing

- **Engine:** unit tests for mixer gain/mute/solo rules, loop wrap-around, seek, reverse, and position conversion. One integration test that renders offline (no device) and compares to an expected buffer.
- **Worker:** each task tested on a short (5–10 s) synthetic or permissively licensed audio fixture, checking output shape and sanity (e.g. tempo of a 120 BPM click track is 120 ± 1).
- **Protocol:** a contract test that runs the worker as a child process and does one full request/response round-trip.
- **Manual check before a release:** the user flow from §1 on the laptop mic with headphones, listening for clicks or drift.

## 10. Decisions made by Claude (not explicitly chosen by the user)

- Svelte for the UI; Signalsmith Stretch for time-stretching; Demucs `htdemucs_6s` for stems; `beat_this` for beats; `tinytag` for tags.
- Speed range 0.25×–1.5×; recording only at 1.0×.
- Library location and hash-based song folders.
- Cleanup runs after the take, never live.
- The click test fallback and the "confirm headphones" prompt instead of a hard block.
- Tuning shows a cents offset and a tuner; the user names their own guitar tuning.
- The studio opens on the full mix before stems are ready.
- CPU PyTorch in the installer, with the CUDA build downloaded on demand.
- No ASIO in v1 (licensing); WASAPI exclusive mode for low-latency monitoring.
- Windows-only for v1.

## 11. Development machine status (checked 2026-12-17)

Already installed: Rust 1.99 (MSVC toolchain), Visual Studio 2026 C++ build tools, WebView2, Node 24, Python 3.13, uv. Still needed, set up as part of the plan: a uv-pinned Python for the worker with CUDA PyTorch, `fpcalc` (Chromaprint), the Tauri CLI, and an AcoustID application key (free registration).

## 12. Research backlog (user request, 2026-12-17)

These are open optimization directions. They are on record so they get researched instead of forgotten. None of them is a v1 commitment.

- **Chord recognition speed.** v1 runs madmom's CNN chord model over the accompaniment stems, split into chunks across CPU cores. Its first timing, before that split, was about 160 s for a 5-minute song, against the §8 target of under 60 s. To research:
  - faster or GPU-based chord models;
  - a smaller chord vocabulary when speed matters;
  - reusing features that other steps already compute (for example the beat model's spectrogram);
  - chord recognition with beat sync, one label per beat instead of 10 frames per second.
- **The app detects slow analysis and offers alternatives.** `analysis.json` already records `timings_s` for each step. The app could compare those timings with the song length and the machine, and notice when a step is slow (CPU-only machine, long song). It would then offer the user choices instead of making them wait, for example:
  - a faster, less accurate chord engine;
  - chords only for the current loop region;
  - running chords later in the background.

  The choice and the measured timings are saved so the app learns what works on that machine.
- **Other candidates** found while building:
  - RoFormer separation models, for cleaner vocals than htdemucs_6s;
  - CPU-only separation time, which is still unmeasured (packaging plan);
  - a CPU fallback when the GPU runs out of memory on smaller cards.
