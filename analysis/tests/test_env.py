import importlib
import sys

import pytest


@pytest.mark.parametrize(
    "name",
    [
        "torch",
        "torchaudio",
        "demucs",
        "beat_this",
        "madmom",
        "librosa",
        "tinytag",
        "acoustid",
        "musicbrainzngs",
        "soundfile",
        "numpy",
    ],
)
def test_imports(name):
    importlib.import_module(name)


def test_torch_device():
    import torch

    assert isinstance(torch.cuda.is_available(), bool)
    name = torch.cuda.get_device_name(0) if torch.cuda.is_available() else "cpu"
    print(f"torch device: {name}", file=sys.stderr)
