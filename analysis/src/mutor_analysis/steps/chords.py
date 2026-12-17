import atexit
import multiprocessing
import os

import numpy as np
from madmom.audio.signal import Signal
from madmom.features.chords import (
    CNNChordFeatureProcessor,
    CRFChordRecognitionProcessor,
)

from mutor_analysis.audio import SR, load_mono

FPS = 10  # CNNChordFeatureProcessor frame rate; a frame is HOP samples
HOP = SR // FPS
CHUNK_S = 30
CONTEXT_S = 2  # more than the CNN's ~1.1 s receptive field, so cut edges don't show
_proc = None  # per-process feature extractor
_pool = None
_pool_size = 0


def _init_worker() -> None:
    global _proc
    _proc = CNNChordFeatureProcessor()


def _features(job: tuple[np.ndarray, int, int | None]) -> np.ndarray:
    audio, skip, keep = job
    feats = _proc(Signal(audio, sample_rate=SR))[skip:]
    return feats if keep is None else feats[:keep]


def _jobs(mix: np.ndarray):
    """Chunks start on frame boundaries, so chunk frame j is global frame start + j."""
    step = CHUNK_S * FPS
    ctx = CONTEXT_S * FPS
    total = -(-len(mix) // HOP)
    for first in range(0, total, step):
        lo = max(first - ctx, 0)
        last = first + step >= total
        hi = len(mix) if last else (first + step + ctx) * HOP
        yield mix[lo * HOP : hi], first - lo, None if last else step


def _get_pool(size: int):
    global _pool, _pool_size
    if _pool is not None and _pool_size < size:
        _pool.terminate()
        _pool = None
    if _pool is None:
        # spawn: the Windows default, and fork-safe elsewhere; kept alive so later songs skip startup
        _pool = multiprocessing.get_context("spawn").Pool(size, _init_worker)
        _pool_size = size
        atexit.register(_pool.terminate)  # avoids Pool.__del__ noise at exit
    return _pool


def _label(raw: str) -> str:
    if raw == "N":
        return "N"
    root, _, quality = raw.partition(":")
    return root + ("m" if quality.startswith("min") else "")


def run(params: dict, progress) -> dict:
    progress(0.0, "Recognizing chords")
    stems = [
        load_mono(params["stems"][n]) for n in ("bass", "guitar", "piano", "other")
    ]
    n = min(len(s) for s in stems)  # stems can differ by a frame
    mix = np.sum([s[:n] for s in stems], axis=0).astype(np.float32)
    jobs = list(_jobs(mix))
    if len(jobs) == 1:
        if _proc is None:
            _init_worker()
        parts = map(_features, jobs)
    else:
        parts = _get_pool(min(os.cpu_count() or 1, len(jobs))).imap(_features, jobs)
    feats = []
    for i, part in enumerate(parts, 1):
        feats.append(part)
        progress(i / len(jobs) * 0.99, "Recognizing chords")
    raw = CRFChordRecognitionProcessor()(np.vstack(feats))
    out: list[dict] = []
    for start, end, label in raw:
        label = _label(str(label))
        if out and out[-1]["label"] == label:
            out[-1]["end"] = round(float(end), 3)
        else:
            out.append(
                {
                    "start": round(float(start), 3),
                    "end": round(float(end), 3),
                    "label": label,
                }
            )
    progress(1.0, "Chords done")
    return {"chords": out}
