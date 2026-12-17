import subprocess

import numpy as np
import pytest
import soundfile as sf

from mutor_analysis.audio import load_mono, load_stereo


def test_load_mono_resamples(chord_progression):
    y = load_mono(str(chord_progression), sr=22050)
    assert y.dtype == np.float32
    assert y.ndim == 1
    assert abs(len(y) - 8 * 22050) <= 2


def test_load_stereo_duplicates_mono(chord_progression):
    x = load_stereo(str(chord_progression))
    assert x.shape == (2, 8 * 44100)
    assert x.dtype == np.float32
    assert np.array_equal(x[0], x[1])


def test_load_rejects_empty(tmp_path):
    path = tmp_path / "empty.wav"
    sf.write(str(path), np.zeros((0, 1), dtype=np.float32), 44100)
    with pytest.raises(ValueError, match="no audio in"):
        load_mono(str(path))
    with pytest.raises(ValueError, match="no audio in"):
        load_stereo(str(path))


def test_click_track_fixture(click_track_120):
    x, sr = sf.read(str(click_track_120))
    assert sr == 44100
    assert len(x) == 8 * 44100
    assert x.ndim == 1


def test_chord_progression_fixture(chord_progression):
    info = sf.info(str(chord_progression))
    assert info.samplerate == 44100
    assert info.channels == 1
    assert info.duration == pytest.approx(8.0, abs=0.01)


def test_silence_fixture(silence_3s):
    x, sr = sf.read(str(silence_3s))
    assert sr == 44100
    assert len(x) == 3 * 44100
    assert not np.any(x)


def test_not_audio_fixture(not_audio):
    assert not_audio.suffix == ".wav"
    with pytest.raises(sf.LibsndfileError):
        sf.read(str(not_audio))


def test_tagged_song_fixture(tagged_song):
    from mutagen.flac import FLAC

    assert tagged_song.suffix == ".flac"
    assert sf.info(str(tagged_song)).duration == pytest.approx(8.0, abs=0.01)
    tags = FLAC(str(tagged_song))
    assert tags["artist"] == ["Test Artist"]
    assert tags["title"] == ["Test Song"]
    assert tags["date"] == ["1999"]
    assert tags["genre"] == ["Rock"]


def test_missing_ffmpeg_message(chord_progression, monkeypatch):
    def gone(*a, **kw):
        raise FileNotFoundError("ffmpeg")

    monkeypatch.setattr(subprocess, "run", gone)
    with pytest.raises(RuntimeError, match=r"ffmpeg not found \(run task setup\)"):
        load_mono(str(chord_progression))
