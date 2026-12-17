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
        timeout=60,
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
