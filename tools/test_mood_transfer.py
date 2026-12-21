"""End-to-end tests of the bundled transfer worker without audio or a model."""
import os
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch
import zlib

import mood_transfer as worker


def index(count):
    keys = sorted(worker.identity(str(i)) for i in range(count))
    rows = b''.join(key + struct.pack('<6h', *([i] * 6)) + bytes([127]) + bytes(127)
                    for i, key in enumerate(keys))
    return worker.VERSION + struct.pack('<II', count, zlib.adler32(rows)) + rows


class Transfer(unittest.TestCase):
    def test_ranks_seed_and_corruption(self):
        for count, size in [(4, 4), (23, 10), (384, 38), (5153, 515)]:
            raw = index(count)
            rows = worker.parse(raw)
            lists = dict(worker.preview(rows, rows))
            self.assertEqual(list(lists), list(worker.NAMES))
            self.assertTrue(all(ids == sorted(rows, reverse=True)[:size] for ids in lists.values()))
            seed = min(rows)
            _, related = next(worker.preview(rows, rows, seed.hex()))
            self.assertEqual(related, sorted(rows)[1:11])
            with self.assertRaises(ValueError):
                worker.parse(raw[:-1] + b'x')

    def test_conversion_and_ambiguous_paths(self):
        key = worker.identity('0')
        rows = worker.parse(index(1))
        scan = ['1\t42\tconverted\tA/音.mp3', 'END']
        self.assertFalse(worker.matches(scan, rows, {})[0])
        self.assertIn(key, worker.matches(scan, rows, {'converted': {key}})[0])
        self.assertFalse(worker.matches(scan, rows, {'converted': {key, b'other'}})[0])
        for bad in [scan[:1], ['0\t42\t0\t../x', 'END'],
                    ['1\t42\t0\ta/音.mp3', *scan]]:
            with self.assertRaises(ValueError):
                worker.matches(bad, rows, {})

    def test_dry_run_cancel_and_swap(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            worker.card_token(root, False)
            self.assertEqual(list(root.iterdir()), [])
            token = worker.card_token(root, True)
            self.assertEqual(worker.card_token(root, False), token)
            raw = index(1)
            mapping = worker.manifest(raw, token, {worker.identity('0'): [('1', 'song.mp3', 42)]})
            worker.publish(root, raw, mapping)
            home = root / 'cinder_moods'
            active = home / 'current'
            self.assertEqual(active.read_bytes(), b'a')
            write = worker.atomic

            def interrupt(path, data):
                if path.name == 'b.map':
                    raise OSError('drive gone')
                write(path, data)

            with patch.object(worker, 'atomic', interrupt), self.assertRaises(OSError):
                worker.publish(root, raw, mapping)
            self.assertEqual(active.read_bytes(), b'a')
            self.assertEqual((home / 'a.map').read_bytes(), mapping)
            with patch.dict(os.environ, FLINT_MOOD_STOP=str(active)), self.assertRaises(ValueError):
                worker.publish(root, raw, mapping)
            self.assertEqual(active.read_bytes(), b'a')
            worker.publish(root, raw, mapping)
            self.assertEqual(active.read_bytes(), b'b')
            (home / 'a.map').write_bytes(b'unrelated')
            with self.assertRaises(ValueError):
                worker.publish(root, raw, mapping)
            self.assertEqual(active.read_bytes(), b'b')
            self.assertEqual((home / 'a.map').read_bytes(), b'unrelated')


if __name__ == '__main__':
    unittest.main()
