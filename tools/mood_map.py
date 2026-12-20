"""Read-only transfer experiment. No filesystem access or sync hooks."""
from collections import defaultdict
from typing import Iterable

from moods import recording_id


# An address in the latest complete device scan. Paths use '/' under MUSIC.
Location = tuple[str, str]


def resolve(index: set[bytes], conversions: Iterable[tuple[str, str]],
            scan: Iterable[tuple[str, str, str]]) -> dict[bytes, list[Location]]:
    """Join validated index IDs to a fresh scan using Flint audio keys.

    conversions holds (source key, verified output key) from successful transfers.
    scan holds (volume, relative path, current audio key). Rebuild from scratch.
    A conflicting conversion or path is left out until a clean scan resolves it.
    """
    sources = defaultdict(set)
    for source, output in conversions:
        if source and output:
            sources[output].add(recording_id(source))

    present = defaultdict(set)
    for volume, path, key in scan:
        if (volume not in ('internal', 'sd') or any(c in path for c in '\\:\0\r\n')
                or any(part in ('', '.', '..') for part in path.split('/'))):
            continue
        present[volume, path].add(key)

    matches = defaultdict(list)
    for location, keys in sorted(present.items()):
        if len(keys) != 1 or not (key := next(iter(keys))):
            continue
        # An exact analysis of the output is authoritative. Otherwise require
        # a single explicit conversion, even if only one candidate is indexed.
        identity = recording_id(key)
        if identity not in index:
            candidates = sources.get(key, ())
            if len(candidates) != 1:
                continue
            identity = next(iter(candidates))
        if identity in index and identity != bytes(16):
            matches[identity].append(location)
    return dict(matches)
