"""Host-only transfer joins, using the same recording IDs as flint moods."""
import unittest

from mood_map import resolve
from moods import recording_id


class Transfer(unittest.TestCase):
    def setUp(self):
        self.song = recording_id('source')
        self.index = {self.song}

    def test_duplicates_moves_and_rescan(self):
        copies = [('sd', 'Two/a.mp3', 'source'), ('internal', 'A/a.mp3', 'source')]
        expected = {self.song: [('internal', 'A/a.mp3'), ('sd', 'Two/a.mp3')]}
        self.assertEqual(resolve(self.index, [], copies * 2), expected)
        moved = [('sd', 'New/音.mp3', 'source')]
        self.assertEqual(resolve(self.index, [], moved), {self.song: [('sd', 'New/音.mp3')]})
        self.assertEqual(resolve(self.index, [], []), {})

    def test_conversion_needs_a_verified_pair(self):
        scan = [('sd', 'A/audio.mp3', 'converted')]
        pairs = [('source', 'converted')]
        self.assertEqual(resolve(self.index, [], scan), {})
        self.assertEqual(resolve(self.index, pairs * 2, scan), {self.song: [('sd', 'A/audio.mp3')]})
        self.assertEqual(resolve(self.index, pairs, [('sd', 'A/audio.mp3', 'other')]), {})
        self.assertEqual(resolve(set(), pairs, scan), {})
        self.assertEqual(resolve(self.index, pairs + [('other', 'converted')], scan), {})
        direct = recording_id('converted')
        self.assertEqual(resolve(self.index | {direct}, pairs, scan), {direct: [('sd', 'A/audio.mp3')]})

    def test_ambiguous_and_invalid_addresses(self):
        scan = [('sd', 'song.mp3', 'source'), ('sd', 'song.mp3', 'changed'),
                ('other', 'song.mp3', 'source'), ('sd', 'empty.mp3', '')]
        for path in ('', '/song', 'C:/song', '../song', 'a//song', 'a/./song', 'a\\song', 'a\0song'):
            scan.append(('internal', path, 'source'))
        self.assertEqual(resolve(self.index, [], scan), {})


if __name__ == '__main__':
    unittest.main()
