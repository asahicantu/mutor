import re

from tinytag import TinyTag


def run(params: dict, progress) -> dict:
    tag = TinyTag.get(params["path"])
    year = re.search(r"\d{4}", tag.year or "")
    return {
        "artist": tag.artist,
        "title": tag.title,
        "album": tag.album,
        "year": int(year.group()) if year else None,
        "genre": tag.genre,
        "duration_s": tag.duration,
    }
