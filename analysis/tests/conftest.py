from pathlib import Path

import numpy as np
import pytest
import soundfile as sf
from mutagen.flac import FLAC

SR = 44100

# MIDI note numbers: C, G, Am, F root-position triads (C4 region), with octave doublings.
CHORDS = [
    ("C", [60, 64, 67]),
    ("G", [55, 59, 62]),
    ("Am", [57, 60, 64]),
    ("F", [53, 57, 60]),
]


def make_chord_progression(path, a4_hz: float = 440.0) -> Path:
    """C, G, Am, F, 2 s each; triad sines plus octave doublings, peak 0.3, 10 ms fades."""
    path = Path(path)
    seg_len = 2 * SR
    fade = int(0.010 * SR)
    envelope = np.ones(seg_len)
    envelope[:fade] = np.linspace(0, 1, fade)
    envelope[-fade:] = np.linspace(1, 0, fade)
    t = np.arange(seg_len) / SR
    parts = []
    for _, notes in CHORDS:
        seg = np.zeros(seg_len)
        for note in notes:
            freq = a4_hz * 2 ** ((note - 69) / 12)
            seg += np.sin(2 * np.pi * freq * t) * 0.05
            seg += np.sin(2 * np.pi * 2 * freq * t) * 0.05
        parts.append(seg * envelope)
    sf.write(str(path), np.concatenate(parts).astype(np.float32), SR)
    return path


def make_click_track(path) -> Path:
    """8 s at 120 BPM: 1 kHz 10 ms clicks every 0.5 s; every 4th click is accented."""
    path = Path(path)
    y = np.zeros(8 * SR, dtype=np.float32)
    t = np.arange(int(0.010 * SR)) / SR
    burst = np.sin(2 * np.pi * 1000 * t).astype(np.float32)
    for k in range(16):
        amp = 1.0 if k % 4 == 0 else 0.5
        start = int(k * 0.5 * SR)
        y[start : start + burst.size] = burst * amp
    sf.write(str(path), y, SR)
    return path


def make_silence(path, secs: float = 3.0) -> Path:
    path = Path(path)
    sf.write(str(path), np.zeros(int(secs * SR), dtype=np.float32), SR)
    return path


def make_not_audio(path) -> Path:
    path = Path(path)
    path.write_text("this is plain text, not audio\n", encoding="utf-8")
    return path


def make_tagged_flac(path) -> Path:
    path = Path(path)
    wav = make_chord_progression(path.with_suffix(".wav"))
    data, _ = sf.read(str(wav))
    wav.unlink()
    sf.write(str(path), data, SR, format="FLAC")
    tags = FLAC(str(path))
    tags["artist"] = "Test Artist"
    tags["title"] = "Test Song"
    tags["date"] = "1999"
    tags["genre"] = "Rock"
    tags.save()
    return path


@pytest.fixture
def chord_progression(tmp_path):
    return make_chord_progression(tmp_path / "chords.wav")


@pytest.fixture
def click_track_120(tmp_path):
    return make_click_track(tmp_path / "click_120.wav")


@pytest.fixture
def silence_3s(tmp_path):
    return make_silence(tmp_path / "silence_3s.wav")


@pytest.fixture
def not_audio(tmp_path):
    return make_not_audio(tmp_path / "not_audio.wav")


@pytest.fixture
def tagged_song(tmp_path):
    return make_tagged_flac(tmp_path / "tagged.flac")


@pytest.fixture
def chord_progression_a446(tmp_path):
    return make_chord_progression(tmp_path / "chords_a446.wav", a4_hz=446.0)
