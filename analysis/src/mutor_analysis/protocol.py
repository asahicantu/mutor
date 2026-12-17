import json
import sys
from collections.abc import Iterator
from typing import TextIO


class Emitter:
    def __init__(self, out: TextIO):
        self.out = out

    def _write(self, event: dict) -> None:
        self.out.write(json.dumps(event) + "\n")
        self.out.flush()

    def progress(self, req_id: str, value: float, message: str = "") -> None:
        value = min(max(float(value), 0.0), 1.0)
        self._write(
            {"id": req_id, "type": "progress", "progress": value, "message": message}
        )

    def result(self, req_id: str, data: dict) -> None:
        self._write({"id": req_id, "type": "result", "data": data})

    def error(self, req_id: str, message: str) -> None:
        self._write({"id": req_id, "type": "error", "error": message})


def read_requests(inp: TextIO) -> Iterator[dict]:
    for line in inp:
        if not line.strip():
            continue
        try:
            request = json.loads(line)
            if not isinstance(request, dict):
                raise TypeError("request must be a JSON object")
        except (ValueError, TypeError) as e:
            yield {"id": None, "task": None, "error": f"parse error: {e}"}
        else:
            yield request


def redirect_stdout_to_stderr() -> TextIO:
    real_stdout = sys.stdout
    sys.stdout = sys.stderr
    return real_stdout
