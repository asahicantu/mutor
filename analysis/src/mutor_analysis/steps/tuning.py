import librosa
import numpy as np

from mutor_analysis.audio import load_mono

SR = 22050


def run(params: dict, progress) -> dict:
    y, _ = load_mono(params["path"], sr=SR)
    # librosa's estimate is noise on silence, so report 0 instead.
    if np.max(np.abs(y)) < 1e-4:
        return {"cents": 0.0}
    # estimate_tuning returns the offset as a fraction of a semitone; x100 gives cents.
    return {"cents": round(float(librosa.estimate_tuning(y=y, sr=SR)) * 100, 1)}
