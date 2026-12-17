import sys
from functools import partial

from mutor_analysis.protocol import Emitter, read_requests, redirect_stdout_to_stderr

STEPS = {
    "ping": lambda params, progress: {"pong": True},
}


def main() -> None:
    out = Emitter(redirect_stdout_to_stderr())
    for req in read_requests(sys.stdin):
        req_id = req.get("id")
        if "error" in req:
            out.error(req_id, req["error"])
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
