import json
import subprocess
from pathlib import Path

import numpy as np
import pytest
import soundfile as sf

from mutor_analysis import cli
from mutor_analysis.audio import load_mono, load_stereo
from mutor_analysis.steps import chords, separate

KEYS = {
    "schemaVersion",
    "source",
    "tags",
    "identify",
    "tuning",
    "beats",
    "stems",
    "chords",
    "timings_s",
}


def test_pipeline_on_fixture(chord_progression, tmp_path):
    out = tmp_path / "out"
    assert cli.main([str(chord_progression), str(out)]) == 0
    a = json.loads((out / "analysis.json").read_text())
    assert KEYS <= a.keys() and a["schemaVersion"] == 1
    assert len(a["stems"]) == 6
    assert not any(Path(p).is_absolute() for p in a["stems"].values())
    assert all((out / p).exists() for p in a["stems"].values())
    assert a["chords"]["chords"]


def test_partial_json_before_stems(chord_progression, tmp_path, monkeypatch):
    def boom(params, progress):
        raise RuntimeError("no gpu")

    monkeypatch.setattr(separate, "run", boom)
    out = tmp_path / "out"
    assert cli.main([str(chord_progression), str(out)]) == 0
    a = json.loads((out / "analysis.json").read_text())
    assert "artist" in a["tags"] and "cents" in a["tuning"] and "beats" in a["beats"]
    assert "error" in a["separate"]
    assert a["chords"] == {"skipped": "no stems"}
    assert "chords" not in a["timings_s"]


def test_unreadable_input_exit_1(not_audio, tmp_path):
    out = tmp_path / "out"
    assert cli.main([str(not_audio), str(out)]) == 1
    a = json.loads((out / "analysis.json").read_text())
    assert set(a) == {"source", "error"}


def test_json_is_valid_after_each_write(chord_progression, tmp_path, monkeypatch):
    seen = []
    real = cli.write_json

    def checked(path, data):
        real(path, data)
        seen.append(json.loads(path.read_text()))

    monkeypatch.setattr(cli, "write_json", checked)
    monkeypatch.setattr(
        separate, "run", lambda p, pr: (_ for _ in ()).throw(ValueError("x"))
    )
    cli.main([str(chord_progression), str(tmp_path / "out")])
    assert len(seen) >= 5


@pytest.mark.parametrize("ext", ["mp3", "m4a"])
def test_decodes_mp3_and_m4a(chord_progression, tmp_path, ext):
    enc = tmp_path / f"c.{ext}"
    subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-i", str(chord_progression), str(enc)],
        check=True,
    )
    assert load_stereo(str(enc)).shape[0] == 2
    assert abs(load_mono(str(enc)).size / 44100 - 8) <= 0.1


def test_stems_written_before_chords(chord_progression, tmp_path, monkeypatch):
    out = tmp_path / "out"
    seen = {}

    def spy(params, progress):
        seen.update(json.loads((out / "analysis.json").read_text()))
        return {"chords": []}

    monkeypatch.setattr(chords, "run", spy)
    cli.main([str(chord_progression), str(out)])
    assert len(seen["stems"]) == 6
    assert not any(Path(p).is_absolute() for p in seen["stems"].values())
    assert "stems" not in seen["separate"]


def test_zero_frame_input_exit_1(tmp_path):
    empty = tmp_path / "empty.wav"
    sf.write(str(empty), np.zeros((0, 1), dtype=np.float32), 44100)
    assert cli.main([str(empty), str(tmp_path / "out")]) == 1
