import numpy as np
import torch
from beat_this.inference import Audio2Beats

from mutor_analysis.audio import load_mono

SR = 22050
_model = None


def run(params: dict, progress) -> dict:
    global _model
    progress(0.0, "Detecting beats")
    if _model is None:
        _model = Audio2Beats(
            device="cuda" if torch.cuda.is_available() else "cpu", dbn=False
        )
    beats, downbeats = _model(load_mono(params["path"], sr=SR), SR)
    beats = [round(float(t), 3) for t in beats]
    tempo = None
    if len(beats) >= 2:
        tempo = round(60 / float(np.median(np.diff(beats))), 1)
    progress(1.0, "Beats done")
    return {
        "beats": beats,
        "downbeats": [round(float(t), 3) for t in downbeats],
        "tempo_bpm": tempo,
    }
