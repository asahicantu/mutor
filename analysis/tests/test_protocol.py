import io
import json
import subprocess
import sys
from pathlib import Path

import pytest

from mutor_analysis import worker
from mutor_analysis.protocol import Emitter

ANALYSIS = Path(__file__).resolve().parents[1]


@pytest.fixture(autouse=True)
def no_fd_redirect(monkeypatch):
    # In-process tests patch sys.stdout; the fd-level dup2 belongs to the subprocess tests.
    monkeypatch.setattr(worker, "redirect_stdout_to_stderr", lambda: sys.stdout)


def run_worker(stdin: bytes, cmd=("uv", "run", "mutor-worker")):
    proc = subprocess.run(
        list(cmd),
        cwd=ANALYSIS,
        input=stdin,
        capture_output=True,
        check=False,
        timeout=300,
    )
    assert proc.returncode == 0, proc.stderr.decode("utf-8", "replace")
    return [json.loads(line) for line in proc.stdout.decode("utf-8").splitlines()]


def test_emitter_writes_one_json_line_each():
    out = io.StringIO()
    emit = Emitter(out)
    emit.progress("1", 0.5, "half")
    emit.result("1", {"a": 1})
    emit.error("1", "boom")
    events = [json.loads(line) for line in out.getvalue().splitlines()]
    assert events == [
        {"id": "1", "type": "progress", "progress": 0.5, "message": "half"},
        {"id": "1", "type": "result", "data": {"a": 1}},
        {"id": "1", "type": "error", "error": "boom"},
    ]


def test_progress_is_clamped():
    out = io.StringIO()
    Emitter(out).progress("1", 1.7)
    assert json.loads(out.getvalue())["progress"] == 1.0


def test_malformed_line_gives_error_and_continues(monkeypatch):
    out = io.StringIO()
    monkeypatch.setattr(
        sys, "stdin", io.StringIO('garbage\n{"id":"1","task":"ping","params":{}}\n')
    )
    monkeypatch.setattr(sys, "stdout", out)
    worker.main()
    error, result = [json.loads(line) for line in out.getvalue().splitlines()]
    assert error["id"] is None and error["type"] == "error"
    assert result == {"id": "1", "type": "result", "data": {"pong": True}}


def test_unknown_task_is_error(monkeypatch):
    out = io.StringIO()
    monkeypatch.setattr(
        sys, "stdin", io.StringIO('{"id":"3","task":"nope","params":{}}\n')
    )
    monkeypatch.setattr(sys, "stdout", out)
    worker.main()
    event = json.loads(out.getvalue())
    assert event["id"] == "3" and event["type"] == "error"


def test_exception_in_step_is_error_and_loop_continues(monkeypatch):
    def boom(params, progress):
        raise RuntimeError("kaput")

    out = io.StringIO()
    monkeypatch.setitem(worker.STEPS, "boom", boom)
    monkeypatch.setattr(
        sys,
        "stdin",
        io.StringIO(
            '{"id":"1","task":"boom","params":{}}\n{"id":"2","task":"ping","params":{}}\n'
        ),
    )
    monkeypatch.setattr(sys, "stdout", out)
    worker.main()
    error, result = [json.loads(line) for line in out.getvalue().splitlines()]
    assert error == {"id": "1", "type": "error", "error": "RuntimeError: kaput"}
    assert result == {"id": "2", "type": "result", "data": {"pong": True}}


def test_sleep_returns_empty_result():
    events = run_worker(b'{"id":"1","task":"sleep","params":{"seconds":0.1}}\n')
    assert events == [{"id": "1", "type": "result", "data": {}}]


def test_worker_subprocess_round_trip():
    events = run_worker(b'{"id":"1","task":"ping","params":{}}\n')
    assert events == [{"id": "1", "type": "result", "data": {"pong": True}}]


def test_stray_output_stays_off_protocol_stdout():
    # os.write(1) bypasses sys.stdout, so only an fd-level guard keeps it off the protocol.
    code = (
        "import os; from mutor_analysis import worker; "
        "worker.STEPS['noise'] = lambda p, pr: (os.write(1, b'raw\\n'), print('printed'), {'ok': True})[2]; "
        "worker.main()"
    )
    events = run_worker(
        b'{"id":"1","task":"noise","params":{}}\n',
        cmd=("uv", "run", "python", "-c", code),
    )
    assert events == [{"id": "1", "type": "result", "data": {"ok": True}}]


def test_non_ascii_request_id_round_trips_as_utf8():
    events = run_worker('{"id":"ñ-1","task":"ping","params":{}}\n'.encode())
    assert events == [{"id": "ñ-1", "type": "result", "data": {"pong": True}}]


def test_worker_handles_m4a(chord_progression, tmp_path, monkeypatch):
    m4a = tmp_path / "c.m4a"
    subprocess.run(
        ["ffmpeg", "-nostdin", "-v", "error", "-i", str(chord_progression), str(m4a)],
        check=True,
    )
    requests = [
        {"id": "1", "task": "tuning", "params": {"path": str(m4a)}},
        {
            "id": "2",
            "task": "separate",
            "params": {"path": str(m4a), "out_dir": str(tmp_path / "stems")},
        },
    ]
    out = io.StringIO()
    monkeypatch.setattr(
        sys, "stdin", io.StringIO("".join(json.dumps(r) + "\n" for r in requests))
    )
    monkeypatch.setattr(sys, "stdout", out)
    worker.main()
    events = [json.loads(line) for line in out.getvalue().splitlines()]
    finals = [e for e in events if e["type"] != "progress"]
    assert [e["type"] for e in finals] == ["result", "result"]


def test_chords_children_stay_off_protocol_stdout(chord_progression, tmp_path):
    # pool children inherit fd 1, so they must inherit the redirect too (3 chunks -> pool)
    code = (
        "import sys, json, numpy as np, soundfile as sf; "
        "from mutor_analysis import worker; from mutor_analysis.steps import chords; "
        f"x, sr = sf.read({str(chord_progression)!r}, dtype='float32'); "
        "x = np.tile(x, 5); "
        f"stems = {{n: {str(tmp_path)!r} + '/' + n + '.wav' for n in ('bass', 'guitar', 'piano', 'other')}}; "
        "[sf.write(p, x, sr) for p in stems.values()]; "
        "chords.CHUNK_S = 15; "
        "worker.main()"
    )
    req = {"id": "1", "task": "chords", "params": {}}
    stems = {
        n: str(tmp_path / f"{n}.wav") for n in ("bass", "guitar", "piano", "other")
    }
    req["params"]["stems"] = stems
    events = run_worker(
        (json.dumps(req) + "\n").encode(), cmd=("uv", "run", "python", "-c", code)
    )
    assert all(e["type"] in ("progress", "result") for e in events)
    assert events[-1]["type"] == "result"
