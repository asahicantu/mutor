import os

import acoustid
import musicbrainzngs
import pytest

from mutor_analysis.steps import identify

NOOP = lambda *a: None


@pytest.fixture
def online(monkeypatch):
    monkeypatch.setenv("MUTOR_ACOUSTID_KEY", "k")
    monkeypatch.setattr(identify.shutil, "which", lambda name: "fpcalc")
    monkeypatch.setattr(acoustid, "fingerprint_file", lambda path: (10, b"fp"))


def lookup_returning(score):
    return lambda *a, **kw: {
        "results": [{"score": score, "recordings": [{"id": "mbid-1"}]}]
    }


def test_missing_path_is_error(online):
    with pytest.raises(KeyError):
        identify.run({}, NOOP)


def test_no_key_skips(monkeypatch):
    monkeypatch.delenv("MUTOR_ACOUSTID_KEY", raising=False)
    assert identify.run({"path": "x"}, NOOP) == {"skipped": "no AcoustID key"}


def test_no_fpcalc_skips(monkeypatch):
    monkeypatch.setenv("MUTOR_ACOUSTID_KEY", "k")
    monkeypatch.setattr(identify.shutil, "which", lambda name: None)
    assert identify.run({"path": "x"}, NOOP) == {"skipped": "fpcalc not found"}


def test_match_returns_metadata(online, monkeypatch):
    monkeypatch.setattr(acoustid, "lookup", lookup_returning(0.9))
    monkeypatch.setattr(
        musicbrainzngs,
        "get_recording_by_id",
        lambda id, includes: {
            "recording": {
                "title": "Song",
                "artist-credit": [{"artist": {"name": "Band"}}],
                "release-list": [{"date": "1995-03-01"}, {"date": "1994"}, {}],
                "tag-list": [
                    {"name": "indie", "count": "2"},
                    {"name": "rock", "count": "9"},
                ],
            }
        },
    )
    assert identify.run({"path": "x"}, NOOP) == {
        "mbid": "mbid-1",
        "artist": "Band",
        "title": "Song",
        "year": 1994,
        "genres": ["rock", "indie"],
        "score": 0.9,
    }


def test_low_score_skips(online, monkeypatch):
    monkeypatch.setattr(acoustid, "lookup", lookup_returning(0.2))
    assert "skipped" in identify.run({"path": "x"}, NOOP)


def test_network_error_skips(online, monkeypatch):
    def boom(*a, **kw):
        raise acoustid.WebServiceError("down")

    monkeypatch.setattr(acoustid, "lookup", boom)
    assert "skipped" in identify.run({"path": "x"}, NOOP)


def mb_returning(rec):
    return lambda id, includes: {"recording": rec}


def test_malformed_lookup_skips(online, monkeypatch):
    monkeypatch.setattr(
        acoustid,
        "lookup",
        lambda *a, **kw: {"results": [{"recordings": [{"id": "m"}]}]},
    )
    assert "skipped" in identify.run({"path": "x"}, NOOP)


def test_malformed_recording_skips(online, monkeypatch):
    monkeypatch.setattr(acoustid, "lookup", lookup_returning(0.9))
    monkeypatch.setattr(
        musicbrainzngs, "get_recording_by_id", mb_returning({"title": "Song"})
    )
    assert "skipped" in identify.run({"path": "x"}, NOOP)


def test_bad_release_date_ignored(online, monkeypatch):
    monkeypatch.setattr(acoustid, "lookup", lookup_returning(0.9))
    rec = {
        "title": "S",
        "artist-credit": [{"artist": {"name": "B"}}],
        "release-list": [{"date": "????"}, {"date": "1994"}],
    }
    monkeypatch.setattr(musicbrainzngs, "get_recording_by_id", mb_returning(rec))
    assert identify.run({"path": "x"}, NOOP)["year"] == 1994


@pytest.mark.network
def test_real_lookup_smoke(chord_progression):
    if not os.environ.get("MUTOR_ACOUSTID_KEY"):
        pytest.skip("MUTOR_ACOUSTID_KEY not set")
    # a synthetic tone matches nothing: we only check it fails soft, not errors
    assert "skipped" in identify.run({"path": str(chord_progression)}, NOOP)
