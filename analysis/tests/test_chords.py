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
