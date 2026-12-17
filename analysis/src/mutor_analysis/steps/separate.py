from pathlib import Path

import librosa
import numpy as np
import soundfile as sf
import torch
from demucs.apply import apply_model
from demucs.pretrained import get_model

from mutor_analysis.audio import load_stereo

_model = None


def run(params: dict, progress) -> dict:
    global _model
    progress(0.0, "Separating stems")
    wav, sr = load_stereo(params["path"])
    device = "cuda" if torch.cuda.is_available() else "cpu"
    if _model is None:
        _model = get_model("htdemucs_6s").eval()
    model = _model.to(device)
    if sr != model.samplerate:
        wav = librosa.resample(wav, orig_sr=sr, target_sr=model.samplerate)
    n = wav.shape[1]

    # Short clips get smaller segments so progress still ticks; songs use the model's own.
    segment = min(model.max_allowed_segment, max(1.0, n / model.samplerate / 6))
    seg_len = int(model.samplerate * segment)
    total = len(range(0, n, int((1 - 0.25) * seg_len)))  # apply_model default overlap
    done = 0

    def on_segment(info: dict) -> None:
        nonlocal done
        if info["state"] == "end":
            done += 1
            progress(min(done / total, 0.99), "Separating stems")

    mix = torch.from_numpy(wav)
    ref = mix.mean(0)
    mix = (mix - ref.mean()) / (ref.std() + 1e-8)
    try:
        out = apply_model(
            model,
            mix[None],
            device=device,
            segment=segment,
            callback=on_segment,
        )[0]
    finally:
        if device == "cuda":
            torch.cuda.empty_cache()
    out = (out * (ref.std() + 1e-8) + ref.mean()).cpu().numpy()

    out_dir = Path(params["out_dir"])
    out_dir.mkdir(parents=True, exist_ok=True)
    stems = {}
    for name, data in zip(model.sources, out, strict=True):
        path = out_dir / f"{name}.wav"
        sf.write(
            str(path), np.ascontiguousarray(data.T), model.samplerate, subtype="FLOAT"
        )
        stems[name] = str(path)
    progress(1.0, "Stems done")
    return {"stems": stems, "sample_rate": int(model.samplerate), "device": device}
