from mutor_analysis.steps import tuning


def test_tuning_detects_sharp(chord_progression_a446):
    cents = tuning.run({"path": str(chord_progression_a446)}, lambda *a: None)["cents"]
    assert 15 <= cents <= 31


def test_tuning_in_tune_is_near_zero(chord_progression):
    cents = tuning.run({"path": str(chord_progression)}, lambda *a: None)["cents"]
    assert abs(cents) < 8


def test_tuning_silence_is_zero(silence_3s):
    assert tuning.run({"path": str(silence_3s)}, lambda *a: None) == {"cents": 0.0}
