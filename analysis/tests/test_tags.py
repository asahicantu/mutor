import io
import json
import sys

import pytest

from mutor_analysis import worker
from mutor_analysis.steps import tags


@pytest.fixture(autouse=True)
def no_fd_redirect(monkeypatch):
    monkeypatch.setattr(worker, "redirect_stdout_to_stderr", lambda: sys.stdout)


def test_tags_reads_fixture(tagged_song):
    result = tags.run({"path": str(tagged_song)}, lambda *a: None)
    assert result["artist"] == "Test Artist"
    assert result["title"] == "Test Song"
    assert result["year"] == 1999
    assert result["genre"] == "Rock"
    assert result["duration_s"] == pytest.approx(8.0, abs=0.1)


def test_tags_untagged_wav_gives_nulls(silence_3s):
    result = tags.run({"path": str(silence_3s)}, lambda *a: None)
    assert result["artist"] is None
    assert result["title"] is None
    assert result["album"] is None
    assert result["year"] is None
    assert result["genre"] is None
    assert result["duration_s"] == pytest.approx(3.0, abs=0.1)


def test_worker_dispatches_tags(monkeypatch, tagged_song):
    out = io.StringIO()
    request = json.dumps(
        {"id": "7", "task": "tags", "params": {"path": str(tagged_song)}}
    )
    monkeypatch.setattr(sys, "stdin", io.StringIO(request + "\n"))
    monkeypatch.setattr(sys, "stdout", out)
    worker.main()
    event = json.loads(out.getvalue())
    assert event["id"] == "7" and event["type"] == "result"
    assert event["data"]["artist"] == "Test Artist"
