"""Flint Moods offline preview and two-slot publication. Standard library only."""
import argparse
from collections import defaultdict
import hashlib
import json
import os
from pathlib import Path
import secrets
import struct
import sys
import tempfile
import zlib

NAMES = ('Calm', 'Focus', 'Uplifting', 'Energetic', 'Melancholy', 'Dance')
VERSION = b'CMOOD001VE12P001'
MAX_MAP = 8 << 20


def identity(key):
    return hashlib.sha256(key.encode()).digest()[:16]


def parse(raw):
    if len(raw) < 24:
        raise ValueError("Incomplete index")
    version, count, check = struct.unpack_from('<16sII', raw)
    if (version != VERSION or not 1 <= count <= 32768 or len(raw) != 24 + count * 156
            or check != zlib.adler32(raw[24:])):
        raise ValueError("Wrong revision or corrupt index")
    rows = {}
    prev = bytes(16)
    for key, *values in struct.iter_unpack('<16s6h128b', raw[24:]):
        if key <= prev or -32768 in values[:6] or max(map(abs, values[6:])) != 127:
            raise ValueError("Invalid mood row")
        rows[key] = values
        prev = key
    return rows


def preview(rows, labels, seed=None):
    available = sorted(rows.keys() & labels.keys())
    if not available:
        raise ValueError('No matches')
    if seed:
        key = bytes.fromhex(seed)
        if key not in available:
            raise ValueError('Choose a recording in this index')
        vector = rows[key][6:]

        def similarity(k):
            other = rows[k][6:]
            return sum(x*y for x, y in zip(vector, other)) / sum(x*x for x in other)**.5

        yield 'Similar songs', sorted((k for k in available if k != key), key=similarity, reverse=True)[:10]
    else:
        for n, name in enumerate(NAMES):
            yield name, sorted(available, key=lambda k: rows[k][n], reverse=True)[:max(10, len(available)//10)]


def atomic(path, data):
    if path.is_symlink():
        raise ValueError("Unexpected symbolic link")
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as out:
        tmp = Path(out.name)
        try:
            out.write(data)
            out.flush()
            os.fsync(out.fileno())
        except BaseException:
            out.close()
            tmp.unlink(missing_ok=True)
            raise
    try:
        os.replace(tmp, path)
    finally:
        tmp.unlink(missing_ok=True)


def card_token(root, create):
    marker = root / 'cinder_moods.id'
    if marker.is_symlink():
        raise ValueError("Unexpected card marker")
    if not marker.exists():
        token = secrets.token_hex(16)
        if create:
            atomic(marker, token.encode())
        return token
    if marker.stat().st_size != 32:
        raise ValueError('Invalid card marker')
    token = marker.read_text('ascii')
    if len(bytes.fromhex(token)) != 16:
        raise ValueError('Invalid card marker')
    return token


def manifest(raw, token, locations):
    body = ''.join(f'{key.hex()}\t{vol}\t{size}\t{name}\n'
                   for key in sorted(locations) for vol, name, size in sorted(locations[key])).encode()
    data = f'CMAP001\t{zlib.adler32(raw)}\t{token}\t{zlib.adler32(body)}\n'.encode() + body
    if len(data) > MAX_MAP:
        raise ValueError('Location map too large')
    return data


def publish(root, raw, mapping):
    """Write and verify both inactive files before switching the reader."""
    home = root / 'cinder_moods'
    if home.is_symlink():
        raise ValueError('Unexpected symbolic link')
    home.mkdir(exist_ok=True)
    selector = home / 'current'
    if selector.is_symlink() or (selector.exists() and selector.stat().st_size != 1):
        raise ValueError('Unknown Moods selector')
    active = selector.read_bytes() if selector.exists() else b''
    if active not in (b'a', b'b', b''):
        raise ValueError('Unknown Moods selector')
    slot = 'b' if active == b'a' else 'a'
    stop = os.getenv('FLINT_MOOD_STOP')
    if stop and Path(stop).exists():
        raise ValueError('Cancelled')
    for ext, signature in (('.mood', b'CMOOD001'), ('.map', b'CMAP001')):
        path = home / (slot + ext)
        if path.is_symlink():
            raise ValueError('Unexpected symbolic link')
        if path.exists():
            with path.open('rb') as old:
                if old.read(len(signature)) != signature:
                    raise ValueError('Unrecognised file in Moods folder')
    for ext, data in (('.mood', raw), ('.map', mapping)):
        path = home / (slot + ext)
        atomic(path, data)
        if path.read_bytes() != data:
            raise ValueError('Transfer verification failed')
    stop = os.getenv('FLINT_MOOD_STOP')
    if stop and Path(stop).exists():
        raise ValueError('Cancelled')
    atomic(selector, slot.encode())


def matches(lines, rows, pairs):
    locations = defaultdict(list)
    seen = set()
    done = False
    for line in lines:
        if line.rstrip('\r\n') == 'END':
            done = True
            break
        vol, size, content, name = line.rstrip('\r\n').split('\t')
        if (vol not in ('0', '1') or any(c in name for c in '\\:\0\r\n')
                or any(p in ('', '.', '..') for p in name.split('/')) or int(size) <= 0):
            raise ValueError('Invalid location')
        loc = vol, name.casefold()
        if loc in seen:
            raise ValueError('Ambiguous path')
        seen.add(loc)
        key = identity(content)
        if key not in rows and len(pairs.get(content, ())) == 1:
            key = next(iter(pairs[content]))
        if key in rows:
            locations[key].append((vol, name, int(size)))
    if not done:
        raise ValueError('Incomplete scan')
    return locations, len(seen)


def report(root, rows, locations):
    # The report is private to this computer. Use textContent in the page and
    # escape script terminators even when a filename contains markup.
    keys = sorted(locations)
    order = {key: n for n, key in enumerate(keys)}
    tracks = []
    for key in keys:
        rel = Path(locations[key][0][1])
        tracks.append([rel.stem, str(rel.parent), rows[key][6:], (root / rel).absolute().as_uri()])
    mixes = {title: [order[k] for k in ids] for title, ids in preview(rows, locations)}
    data = json.dumps(dict(tracks=tracks, mixes=mixes), separators=(',', ':')).replace('<', r'\u003c')
    return TEMPLATE.replace('DATA_HERE', data).encode()


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument('command', choices=['preview', 'send'])
    parser.add_argument('index', type=Path)
    parser.add_argument('--internal', type=Path)
    parser.add_argument('--sd', type=Path)
    parser.add_argument('--pairs', type=Path)
    parser.add_argument('--seed')
    parser.add_argument('--explore', type=Path)
    parser.add_argument('--apply', action='store_true')
    args = parser.parse_args()
    if args.index.stat().st_size > 24 + 156*32768:
        raise ValueError('Oversized index')
    raw = args.index.read_bytes()
    rows = parse(raw)
    pairs = defaultdict(set)
    if args.pairs and args.pairs.exists():
        for line in args.pairs.read_text().splitlines():
            source, output = line.split('\t')
            pairs[output].add(identity(source))
    locations, total = matches(sys.stdin, rows, pairs)
    print(f'{len(locations)}/{len(rows)} recordings matched, {total - sum(map(len, locations.values()))} unmatched files')
    if args.command == 'preview':
        if args.explore:
            directory = args.pairs.parent
            directory.mkdir(parents=True, exist_ok=True)
            path = directory / 'explore.html'
            atomic(path, report(args.explore, rows, locations))
            print(f'Open {path}')
            return
        for title, ids in preview(rows, locations, args.seed):
            print(f'\n{title} ({len(ids)})')
            for k in ids:
                print(k.hex(), locations[k][0][1])
        return
    if not locations:
        raise ValueError('No matching recordings. Previous transfer preserved.')
    token = card_token(args.sd, False) if args.sd else '-'
    mapping = manifest(raw, token, locations)
    print(f'{len(raw)} index bytes + {len(mapping)} map bytes')
    if args.apply:
        if args.sd:
            token = card_token(args.sd, True)
            mapping = manifest(raw, token, locations)
        publish(args.internal, raw, mapping)
        print('Moods transferred and verified')
    else:
        print('Preview only. Add --apply to send.')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError) as exc:
        sys.exit(str(exc))
