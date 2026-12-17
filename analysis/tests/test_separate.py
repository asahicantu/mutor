import io
import json
import subprocess
import sys
import time
from pathlib import Path

import numpy as np
import pytest
import soundfile as sf

from mutor_analysis import worker
from mutor_analysis.steps import separate

ANALYSIS = Path(__file__).resolve().parents[1]
NAMES = {"vocals", "drums", "bass", "guitar", "piano", "other"}


@pytest.fixture(scope="module")
def sep(tmp_path_factory):
    from conftest import make_chord_progression

    d = tmp_path_factory.mktemp("sep")
    mix = make_chord_progression(d / "chords.wav")
    calls = []
    t0 = time.time()
    result = separate.run(
        {"path": str(mix), "out_dir": str(d / "stems")},
        lambda f, m=None: calls.append(f),
    )
    print(f"separation seconds: {time.time() - t0:.1f}, device {result['device']}")
    return mix, result, calls


def test_writes_six_stems(sep):
    mix, result, _ = sep
    assert set(result["stems"]) == NAMES
    n = sf.info(str(mix)).frames
    for name, p in result["stems"].items():
        assert Path(p).name == f"{name}.wav"
        info = sf.info(p)
        assert info.subtype == "FLOAT"
        assert info.samplerate == result["sample_rate"] == 44100
        assert abs(info.frames - n) <= 1


def test_stems_sum_close_to_mix(sep):
    mix, result, _ = sep
    m, _ = sf.read(str(mix), always_2d=True)
    total = sum(sf.read(p, always_2d=True)[0] for p in result["stems"].values())
    total = total.mean(axis=1, keepdims=True)  # fixture mix is mono, stems are stereo
    k = min(len(m), len(total))
    corr = np.corrcoef(m[:k].ravel(), total[:k].ravel())[0, 1]
    print(f"sum-vs-mix correlation: {corr:.4f}")
    assert corr > 0.9


def test_progress_reported_often(sep):
    _, _, calls = sep
    assert len(calls) >= 5
    assert calls == sorted(calls)
    assert calls[-1] == 1.0


def test_no_stdout_pollution(chord_progression, tmp_path):
    req = json.dumps(
        {
            "id": "1",
            "task": "separate",
            "params": {"path": str(chord_progression), "out_dir": str(tmp_path / "o")},
        }
    )
    proc = subprocess.run(
        ["uv", "run", "mutor-worker"],
        cwd=ANALYSIS,
        input=(req + "\n").encode(),
        capture_output=True,
        check=False,
        timeout=600,
    )
    assert proc.returncode == 0
    events = [json.loads(line) for line in proc.stdout.decode("utf-8").splitlines()]
    assert events[-1]["type"] == "result"


def test_not_audio_is_error(monkeypatch, not_audio, tmp_path):
    out = io.StringIO()
    monkeypatch.setattr(worker, "redirect_stdout_to_stderr", lambda: sys.stdout)
    reqs = [
        {
            "id": "1",
            "task": "separate",
            "params": {"path": str(not_audio), "out_dir": str(tmp_path / "o")},
        },
        {"id": "2", "task": "ping"},
    ]
    monkeypatch.setattr(
        sys, "stdin", io.StringIO("\n".join(json.dumps(r) for r in reqs) + "\n")
    )
    monkeypatch.setattr(sys, "stdout", out)
    worker.main()
    events = [json.loads(line) for line in out.getvalue().splitlines()]
    assert any(e["type"] == "error" and e["id"] == "1" for e in events)
    assert events[-1]["type"] == "result" and events[-1]["id"] == "2"
