import os
import shutil
import socket

import acoustid
import musicbrainzngs

musicbrainzngs.set_useragent("mutor", "0.1")  # no contact, by design
MIN_SCORE = 0.5
TIMEOUT = 10


def run(params: dict, progress) -> dict:
    path = params["path"]
    key = os.environ.get("MUTOR_ACOUSTID_KEY")
    if not key:
        return {"skipped": "no AcoustID key"}
    if not shutil.which("fpcalc"):
        return {"skipped": "fpcalc not found"}
    old_timeout = socket.getdefaulttimeout()
    socket.setdefaulttimeout(TIMEOUT)  # musicbrainzngs has no per-call timeout
    try:
        progress(0.0, "Identifying song")
        duration, fp = acoustid.fingerprint_file(path)
        found = acoustid.lookup(key, fp, duration, meta="recordings", timeout=TIMEOUT)
        matches = [
            (r["score"], rec["id"])
            for r in found.get("results", [])
            for rec in r.get("recordings", [])
            if r["score"] >= MIN_SCORE
        ]
        if not matches:
            return {"skipped": "no match"}
        score, mbid = max(matches)
        rec = musicbrainzngs.get_recording_by_id(
            mbid, includes=["artists", "releases", "tags"]
        )["recording"]
        years = [
            int(r["date"][:4])
            for r in rec.get("release-list", [])
            if r.get("date", "")[:4].isdigit()
        ]
        tags = sorted(rec.get("tag-list", []), key=lambda t: -int(t.get("count", 0)))
        return {
            "mbid": mbid,
            "artist": rec["artist-credit"][0]["artist"]["name"],
            "title": rec["title"],
            "year": min(years) if years else None,
            "genres": [t["name"] for t in tags],
            "score": score,
        }
    except (acoustid.AcoustidError, musicbrainzngs.MusicBrainzError, OSError) as e:
        return {"skipped": f"lookup failed: {e}"}
    except (KeyError, IndexError, ValueError, TypeError) as e:
        return {"skipped": f"malformed response: {e!r}"}
    finally:
        socket.setdefaulttimeout(old_timeout)
