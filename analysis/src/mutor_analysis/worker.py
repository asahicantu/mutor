import sys
import time
from functools import partial

from mutor_analysis.protocol import Emitter, read_requests, redirect_stdout_to_stderr
from mutor_analysis.steps import beats, chords, identify, separate, tags, tuning


def _sleep(params: dict, progress) -> dict:
    """Test hook: stays busy without writing anything."""
    time.sleep(float(params["seconds"]))
    return {}


STEPS = {
    "sleep": _sleep,
    "ping": lambda params, progress: {"pong": True},
    "beats": beats.run,
    "chords": chords.run,
    "identify": identify.run,
    "separate": separate.run,
    "tags": tags.run,
    "tuning": tuning.run,
}


def main() -> None:
    # The Rust parent sends UTF-8; Windows stdin defaults to cp1252.
    reconfigure = getattr(sys.stdin, "reconfigure", None)
    if reconfigure:
        reconfigure(encoding="utf-8", errors="replace")
    out = Emitter(redirect_stdout_to_stderr())
    for req in read_requests(sys.stdin):
        req_id = req.get("id")
        if "_parse_error" in req:
            out.error(req_id, req["_parse_error"])
            continue
        try:
            step = STEPS.get(req.get("task"))
            if step is None:
                raise ValueError(f"unknown task: {req.get('task')}")
            out.result(
                req_id, step(req.get("params") or {}, partial(out.progress, req_id))
            )
        except Exception as e:  # noqa: BLE001 - the worker must survive any task failure
            out.error(req_id, f"{type(e).__name__}: {e}")


if __name__ == "__main__":
    main()
