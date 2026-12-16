"""Organized track systems over the oceans: North Atlantic Tracks (NAT) and
the Pacific Organized Track System (PACOTS).

Each track is a dictionary with its identifier, direction, publishing
center, NOTAM number, track message identifier (TMI), validity period
(``valid_from``, ``valid_to``, ISO 8601 UTC), points (with coordinates when
given as such), flight levels and connecting routes.

Named points (e.g. ``RESNO``) come without coordinates in the messages:
``resolve_points()`` places them with a source of navigation points.

>>> from thrust.navpoints import AixmNavpointsSource
>>> from thrust.oceanic import fetch_faa_nat, resolve_points
>>> tracks = fetch_faa_nat()  # doctest: +SKIP
>>> source = AixmNavpointsSource("AIRAC_2508")  # doctest: +SKIP
>>> tracks = resolve_points(tracks, source)  # doctest: +SKIP
"""

from __future__ import annotations

import urllib.request
from typing import Any

from .core.oceanic import (
    FAA_NAT_URL,
    parse_faa_nat,
    parse_nat,
    parse_nms_notams,
    parse_pacots,
    resolve_points,
)

__all__ = [
    "FAA_NAT_URL",
    "fetch_faa_nat",
    "parse_faa_nat",
    "parse_nat",
    "parse_nms_notams",
    "parse_pacots",
    "resolve_points",
]


def fetch_faa_nat(timeout: float = 60) -> list[dict[str, Any]]:
    """Fetch and parse the current North Atlantic tracks from the FAA."""
    request = urllib.request.Request(
        FAA_NAT_URL, headers={"User-Agent": "thrust"}
    )
    with urllib.request.urlopen(request, timeout=timeout) as response:
        return parse_faa_nat(response.read().decode())
