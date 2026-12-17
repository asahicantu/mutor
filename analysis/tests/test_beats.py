import json
import subprocess
from pathlib import Path

import pytest

from mutor_analysis.steps import beats

ANALYSIS = Path(__file__).resolve().parents[1]


@pytest.fixture(scope="module")
def click_result(tmp_path_factory):
    from conftest import make_click_track

    path = make_click_track(tmp_path_factory.mktemp("clicks") / "click.wav")
    return beats.run({"path": str(path)}, lambda *a: None)


def test_click_track_tempo(click_result):
    assert 118 <= click_result["tempo_bpm"] <= 122


def test_click_track_beat_count(click_result):
    assert 14 <= len(click_result["beats"]) <= 17


def test_downbeats_subset_of_beats(click_result):
    for d in click_result["downbeats"]:
        assert any(abs(d - b) <= 0.05 for b in click_result["beats"])


def test_silence_gives_empty(silence_3s):
    result = beats.run({"path": str(silence_3s)}, lambda *a: None)
    assert len(result["beats"]) < 3


def test_no_stdout_pollution(click_track_120):
    req = json.dumps(
        {"id": "1", "task": "beats", "params": {"path": str(click_track_120)}}
    )
    proc = subprocess.run(
        ["uv", "run", "mutor-worker"],
        cwd=ANALYSIS,
        input=(req + "\n").encode(),
        capture_output=True,
        check=False,
        timeout=300,
    )
    assert proc.returncode == 0
    lines = proc.stdout.decode("utf-8").splitlines()
    events = [json.loads(line) for line in lines]
    assert events[-1]["type"] == "result"
