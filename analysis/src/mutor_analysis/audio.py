import librosa
import numpy as np
import soundfile as sf


def load_mono(path: str, sr: int | None = None) -> tuple[np.ndarray, int]:
    y, rate = librosa.load(path, sr=sr, mono=True)
    if y.size == 0:
        raise ValueError(f"no audio in {path}")
    return y.astype(np.float32), rate


def load_stereo(path: str) -> tuple[np.ndarray, int]:
    data, rate = sf.read(path, dtype="float32", always_2d=True)
    if data.shape[0] == 0:
        raise ValueError(f"no audio in {path}")
    data = data.T
    if data.shape[0] == 1:
        data = np.repeat(data, 2, axis=0)
    return data[:2], rate
