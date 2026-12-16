from thrust.field15 import parse


def test_parse() -> None:
    route = "N0430F300 FISTO6B FISTO DCT POI DCT PEPAX UT182 NIMER/N0401F240"
    assert parse(route) == [
        {"speed": {"kts": 430}, "altitude": {"FL": 300}},
        {"SID": "FISTO6B"},
        {"waypoint": "FISTO"},
        "DCT",
        {"waypoint": "POI"},
        "DCT",
        {"waypoint": "PEPAX"},
        {"airway": "UT182"},
        {"waypoint": "NIMER"},
        {"speed": {"kts": 401}, "altitude": {"FL": 240}},
    ]
