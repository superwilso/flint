"""Offline worker regressions. Use Python with NumPy, no model or music."""
import contextlib
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from types import SimpleNamespace

import numpy as np

import moods


class Moods(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.args = SimpleNamespace(out=root/'mix.mood', cache=root, jobs=1, rebuild=False)
        self.files = {}
        for n in (2, 1):
            path = root/f'{n}.flac'
            path.write_bytes(bytes([n]))
            self.files[bytes([n])*16] = path
        self.presets = np.eye(6, 512)

    def run_job(self, encode):
        with patch.object(moods, 'encoder', return_value=encode), contextlib.redirect_stdout(io.StringIO()):
            moods.analyse(self.args, self.files, self.presets, b'')
        return self.args.out.read_bytes()

    def test_sort_cache_damage_and_removed_song(self):
        calls = []

        def encode(path):
            calls.append(path)
            return np.eye(1, 512, int(path.stem), dtype='<f4')[0]

        first = self.run_job(encode)
        self.assertEqual(len(first), 24 + 2*156)
        self.assertEqual(first[24:40], bytes([1])*16)
        self.files = dict(reversed(list(self.files.items())))
        self.assertEqual(first, self.run_job(encode))
        self.assertEqual(len(calls), 2)
        blobs = list(self.args.cache.rglob("*.vec"))
        blobs[0].write_bytes(blobs[1].read_bytes())
        self.assertEqual(first, self.run_job(encode))
        self.assertEqual(len(calls), 3)
        blobs[1].write_bytes(b"cut short")
        self.assertEqual(first, self.run_job(encode))
        self.assertEqual(len(calls), 4)
        self.files.popitem()
        self.assertEqual(len(self.run_job(encode)), 24 + 156)
        self.args.rebuild = True
        self.run_job(encode)
        self.assertEqual(len(calls), 5)

    def test_interrupted_scan_and_recovery(self):
        self.args.out.write_bytes(b"old")
        def partial(path):
            if path.stem == '1':
                raise KeyboardInterrupt
            return self.presets[0].astype('<f4')
        with self.assertRaises(KeyboardInterrupt):
            self.run_job(partial)
        self.assertEqual(self.args.out.read_bytes(), b"old")
        self.assertEqual(len(list(self.args.cache.rglob('*.vec'))), 1)
        remaining = []
        def finish(path):
            remaining.append(path.stem)
            return self.presets[1].astype('<f4')
        self.assertEqual(len(self.run_job(finish)), 336)
        self.assertEqual(remaining, ["1"])

    def test_file_changed_during_analysis(self):
        def change(path):
            path.write_bytes(b"new media")
            return self.presets[0].astype('<f4')
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(ValueError):
            self.run_job(change)
        self.assertFalse(self.args.out.exists())
        self.assertFalse(list(self.args.cache.rglob('*.vec')))


if __name__ == '__main__':
    unittest.main()
