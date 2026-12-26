import json
from pathlib import Path

import pytest

from thrust.oceanic import parse_faa_nat, resolve_points

DATA = Path(__file__).parent / "data"


def test_faa_nat() -> None:
    tracks = parse_faa_nat((DATA / "faa_nat.json").read_text())
    assert [t["ident"] for t in tracks] == list("VWXYZABCDEF")
    x = tracks[2]
    assert x["source"] == "CZQX"
    assert x["direction"] == "east"
    assert x["tmi"] == "351"
    assert x["valid_from"] == "2026-12-17T01:00:00Z"
    assert x["valid_to"] == "2026-12-17T08:00:00Z"
    assert x["points"][1] == {
        "name": "5230/50",
        "latitude": 52.5,
        "longitude": -50.0,
    }
    assert x["east_levels"] == [340, 350, 360, 370, 380, 390, 400]
    assert x["nar"] == ["N619B", "N605A"]
    assert x["eur"] == []
    json.dumps(tracks)


def test_resolve_points() -> None:
    tracks = parse_faa_nat((DATA / "faa_nat.json").read_text())
    positions = {
        "NEEKO": [(53.5, -56.0), (-40.0, 170.0)],
        "RESNO": [(55.0, -15.0)],
    }
    resolved = resolve_points(tracks, lambda name: positions.get(name, []))
    v = resolved[0]
    assert v["points"][0] == {
        "name": "NEEKO",
        "latitude": 53.5,
        "longitude": -56.0,
    }
    assert v["points"][5]["longitude"] == -15.0
    assert "latitude" not in v["points"][6]  # NETKI: unknown here


def test_fetch_faa_nat_fallback() -> None:
    """The JSON feed first; the text page when it fails or has no tracks."""
    from thrust.oceanic import FAA_NAT_TEXT_URL, FAA_NAT_URL, fetch_faa_nat_with

    feed = (DATA / "faa_nat.json").read_text()
    calls: list[str] = []

    def feed_ok(url: str) -> str:
        calls.append(url)
        return feed

    assert len(fetch_faa_nat_with(feed_ok, 2026)) == 11
    assert calls == [FAA_NAT_URL]

    def feed_down(url: str) -> str:
        calls.append(url)
        if url == FAA_NAT_URL:
            raise OSError("down")
        return "<html><pre>nothing</pre></html>"

    # no track on the text page either: the error of the feed
    calls.clear()
    with pytest.raises(OSError, match="down"):
        fetch_faa_nat_with(feed_down, 2026)
    assert calls == [FAA_NAT_URL, FAA_NAT_TEXT_URL]
