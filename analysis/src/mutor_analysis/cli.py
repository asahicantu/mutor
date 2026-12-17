import hashlib
import json
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from mutor_analysis.steps import beats, chords, identify, separate, tags, tuning


def write_json(path: Path, data: dict) -> None:
    tmp = path.with_name(path.name + ".tmp")
    tmp.write_text(json.dumps(data, indent=2), encoding="utf-8")
    os.replace(tmp, path)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while chunk := f.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def decode(src: Path, dst: Path) -> None:
    # m4a/AAC only decodes through ffmpeg here, so every input goes through it once.
    r = subprocess.run(
        [
            "ffmpeg",
            "-nostdin",
            "-v",
            "error",
            "-i",
            str(src),
            "-ac",
            "2",
            "-ar",
            "44100",
            "-c:a",
            "pcm_f32le",
            "-y",
            str(dst),
        ],
        check=False,
        capture_output=True,
    )
    if r.returncode != 0:
        raise ValueError(r.stderr.decode(errors="replace").strip() or "ffmpeg failed")


def _progress(name: str):
    last = [-1]

    def report(fraction: float, message: str = "") -> None:
        pct = int(fraction * 100) // 10 * 10
        if pct != last[0]:
            last[0] = pct
            print(f"[{name}] {pct}%", file=sys.stderr, flush=True)

    return report


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    if len(args) != 2:
        print("usage: mutor-analyze <file> <out_dir>", file=sys.stderr)
        return 2
    src, out = Path(args[0]).resolve(), Path(args[1]).resolve()
    out.mkdir(parents=True, exist_ok=True)
    result_path = out / "analysis.json"
    result: dict = {"source": {"path": str(src)}}

    with tempfile.TemporaryDirectory() as tmp:
        mix = Path(tmp) / "mix.wav"
        try:
            result["source"]["sha256"] = sha256(src)
            decode(src, mix)
        except Exception as e:  # noqa: BLE001
            write_json(
                result_path,
                {"source": result["source"], "error": f"{type(e).__name__}: {e}"},
            )
            print(f"unreadable input: {e}", file=sys.stderr)
            return 1

        result.update(schemaVersion=1, timings_s={})

        def step(name, module, params):
            t = time.perf_counter()
            try:
                value = module.run(params, _progress(name))
            except Exception as e:  # noqa: BLE001
                value = {"error": f"{type(e).__name__}: {e}"}
            result["timings_s"][name] = round(time.perf_counter() - t, 1)
            result[name] = value
            if name == "separate" and "stems" in value:
                # Stems are stored relative to out_dir, before the write below.
                result["stems"] = {
                    n: Path(os.path.relpath(p, out)).as_posix()
                    for n, p in value["stems"].items()
                }
                result[name] = {k: v for k, v in value.items() if k != "stems"}
            write_json(result_path, result)
            return value

        step("tags", tags, {"path": str(src)})
        step("identify", identify, {"path": str(src)})
        step("tuning", tuning, {"path": str(mix)})
        step("beats", beats, {"path": str(mix)})
        write_json(result_path, result)  # the studio can open from here
        sep = step(
            "separate", separate, {"path": str(mix), "out_dir": str(out / "stems")}
        )
        if "stems" in sep:
            step("chords", chords, {"stems": sep["stems"]})
    return 0


if __name__ == "__main__":
    sys.exit(main())
