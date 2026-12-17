import numpy as np
import soundfile as sf

from mutor_analysis.steps import chords

NAMES = ["bass", "guitar", "piano", "other"]


def _stems(tmp_path, piano_src):
    data, sr = sf.read(str(piano_src), dtype="float32")
    stems = {}
    for n in NAMES:
        p = tmp_path / f"{n}.wav"
        sf.write(str(p), data if n == "piano" else np.zeros_like(data), sr)
        stems[n] = str(p)
    return {"stems": stems}


def test_progression_labels(tmp_path, chord_progression):
    out = chords.run(_stems(tmp_path, chord_progression), lambda *a: None)["chords"]
    real = [c for c in out if c["label"] != "N"]
    assert [c["label"] for c in real] == ["C", "G", "Am", "F"]
    for c, t in zip(real[1:], (2, 4, 6)):
        assert abs(c["start"] - t) < 0.4


def test_silence_is_no_chord(tmp_path, silence_3s):
    out = chords.run(_stems(tmp_path, silence_3s), lambda *a: None)["chords"]
    assert all(c["label"] == "N" for c in out)


def test_labels_normalized(tmp_path, chord_progression):
    out = chords.run(_stems(tmp_path, chord_progression), lambda *a: None)["chords"]
    assert out and all(":" not in c["label"] for c in out)


def _long(tmp_path, chord_progression, reps=9):
    data, sr = sf.read(str(chord_progression), dtype="float32")
    p = tmp_path / "long.wav"
    sf.write(str(p), np.tile(data, reps), sr)
    return _stems(tmp_path, p)


def test_chunked_matches_single(tmp_path, chord_progression, monkeypatch):
    params = _long(tmp_path, chord_progression)
    chunked = chords.run(params, lambda *a: None)["chords"]
    monkeypatch.setattr(chords, "CHUNK_S", 10_000)
    single = chords.run(params, lambda *a: None)["chords"]
    total = 72

    def inner(cs):
        return [c for c in cs if 2 < c["start"] < total - 2]

    a, b = inner(chunked), inner(single)
    assert [c["label"] for c in a] == [c["label"] for c in b]
    assert all(abs(x["start"] - y["start"]) <= 0.2 for x, y in zip(a, b, strict=True))


def test_progress_per_chunk(tmp_path, chord_progression):
    seen = []
    chords.run(_long(tmp_path, chord_progression), lambda f, m="": seen.append(f))
    assert len(seen) >= 3
    assert seen == sorted(seen) and seen[-1] == 1.0
