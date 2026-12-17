import os
import tempfile

import numpy as np
import soundfile as sf
from madmom.features.chords import (
    CNNChordFeatureProcessor,
    CRFChordRecognitionProcessor,
)

from mutor_analysis.audio import load_mono

SR = 44100
_features = None
_recognizer = None


def _label(raw: str) -> str:
    if raw == "N":
        return "N"
    root, _, quality = raw.partition(":")
    return root + ("m" if quality.startswith("min") else "")


def run(params: dict, progress) -> dict:
    global _features, _recognizer
    progress(0.0, "Recognizing chords")
    if _features is None:
        _features = CNNChordFeatureProcessor()
        _recognizer = CRFChordRecognitionProcessor()
    stems = [
        load_mono(params["stems"][n], sr=SR)[0]
        for n in ("bass", "guitar", "piano", "other")
    ]
    n = min(len(s) for s in stems)  # stems can differ by a frame
    mix = np.sum([s[:n] for s in stems], axis=0).astype(np.float32)
    fd, tmp = tempfile.mkstemp(suffix=".wav")
    os.close(fd)
    try:
        sf.write(tmp, mix, SR)
        raw = _recognizer(_features(tmp))
    finally:
        os.remove(tmp)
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
