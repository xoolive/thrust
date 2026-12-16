import json
from pathlib import Path

from thrust.oceanic import parse_faa_nat, parse_pacots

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
    assert x["routes"] == [{"kind": "NAR", "route": "N619B N605A"}]
    json.dumps(tracks)


def test_pacots_tdm() -> None:
    text = (
        "(TDM TRK A 261103190001 2611031900 2611040800 PUPPI CRESP 23N170W "
        "25N180E 27N170E 28N160E 31N150E TONIK RTS/PHNL KEOLA PUPPI TONIK "
        "G223 BEGAD RMK/TRK B NOT AVAILABLE )"
    )
    (track,) = parse_pacots(text)
    assert track["ident"] == "A"
    assert track["source"] == "KZAK"
    assert track["valid_from"] == "2026-11-03T19:00:00Z"
    assert [p["name"] for p in track["points"]][-1] == "TONIK"
    assert track["remarks"] == "TRK B NOT AVAILABLE"
