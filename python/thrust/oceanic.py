"""Organized track systems over the oceans: North Atlantic Tracks (NAT).

Each track is a dictionary with its identifier, direction, publishing
center, NOTAM number, track message identifier (TMI), validity period
(``valid_from``, ``valid_to``, ISO 8601 UTC), points (with coordinates when
given as such), flight levels, and North American (NAR) and European routes.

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
    FAA_NAT_TEXT_URL,
    FAA_NAT_URL,
    fetch_faa_nat_with,
    parse_faa_nat,
    parse_faa_nat_text,
    parse_nat,
    resolve_points,
)

__all__ = [
    "FAA_NAT_TEXT_URL",
    "FAA_NAT_URL",
    "fetch_faa_nat",
    "fetch_faa_nat_with",
    "parse_faa_nat",
    "parse_faa_nat_text",
    "parse_nat",
    "resolve_points",
]


def fetch_faa_nat(timeout: float = 60) -> list[dict[str, Any]]:
    """Fetch and parse the current North Atlantic tracks from the FAA: the
    JSON feed (``FAA_NAT_URL``), or when it fails or has no tracks, the text
    page (``FAA_NAT_TEXT_URL``), as the Rust ``fetch_faa_nat`` (the fallback
    is the Rust one, the pages are fetched with urllib)."""

    def get(url: str) -> str:
        request = urllib.request.Request(url, headers={"User-Agent": "thrust"})
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return response.read().decode()

    return fetch_faa_nat_with(get)
