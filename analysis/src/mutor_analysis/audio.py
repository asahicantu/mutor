import subprocess

import numpy as np

SR = 44100


def _decode(path: str, channels: int, sr: int) -> np.ndarray:
    # One ffmpeg decode for every format (m4a only works through it), so every step hears the same samples.
    cmd = ["ffmpeg", "-nostdin", "-v", "error", "-i", str(path)]
    cmd += ["-f", "f32le", "-ac", str(channels), "-ar", str(sr), "pipe:1"]
    try:
        r = subprocess.run(cmd, capture_output=True, check=False)
    except FileNotFoundError:
        raise RuntimeError("ffmpeg not found (run task setup)") from None
    if r.returncode != 0:
        raise ValueError(r.stderr.decode(errors="replace").strip() or "ffmpeg failed")
    data = np.frombuffer(r.stdout, dtype=np.float32)
    data = data[: data.size // channels * channels]
    if data.size == 0:
        raise ValueError(f"no audio in {path}")
    return data if channels == 1 else data.reshape(-1, channels).T.copy()


def load_mono(path: str, sr: int = SR) -> np.ndarray:
    return _decode(path, 1, sr)


def load_stereo(path: str, sr: int = SR) -> np.ndarray:
    return _decode(path, 2, sr)
