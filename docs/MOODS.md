# Offline mood analysis pilot

The experimental `flint moods` command builds a separate file on the computer.
Normal scans and syncs never invoke it. It does not write music tags, import a
SensMe cache, or copy anything to the player. The player app cannot open it yet.

## Run a trial

Use a source build and Python 3.10 or newer with NumPy, ONNX Runtime (CPU) and
imageio-ffmpeg. Supply the quantised Vibe-Embed v1.2 audio encoder and the six
previously authored preset vectors. These are separate evaluation assets.
Flint checks their SHA-256 against the exact revisions in `tools/moods.py`.
There is no automatic download. A different model or preset set needs its own
revision and a compatible reader.

```sh
flint moods Music --model mn20.onnx --presets presets.npy --out trial.mood
flint moods --list tracks.txt --python /path/to/python --model mn20.onnx --presets presets.npy --out sample.mood --jobs 4
```

A folder includes the FLAC and MP3 files the library scanner sees. A UTF-8 list
has one file per line, with relative paths resolved beside the list. Choose one
to eight workers (default two). The trial accepts up to 32,768 distinct recordings.
Keep the source library still while it runs.

The worker decodes up to ten minutes of each recording as 32 kHz mono in ten-second
windows. A final fragment under two seconds is discarded. A recording shorter
than two seconds, a decode error or an incompatible model stops publication.
The previous index stays intact. The full vectors are cached under
`moods/VE12P001` in the usual cache or the folder given by `--cache`.
Ctrl+C cancels the job. Repeat the command to reuse complete records.
`--rebuild` repeats the analysis for this input. Keep the cache and any previews
private.

A move or a retag that preserves Flint's audio key reuses the vector. Duplicate keys
yield one row. Transcoding generally changes that key. Analyse the converted file
separately until sync has an explicit source-to-destination mapping. An output
contains only the current selection, so removing a song leaves no stale row.

## Check the output

From Cinder's player workspace run
`cargo run -p cinder-core --example mood_review -- /path/to/sample.mood --more`
on a small selection. This shows six independent top tens and ten similar
recordings per seed. Omitting `--more` prints five neighbours. Printing all
seeds takes quadratic time. The versioned index format is in Cinder's v0.5 plan.

Run `cargo test --workspace` for file identity and CLI checks. Run
`python3 tools/test_moods.py` with NumPy for cache recovery and cancellation tests.
No music or model is required for those tests.

## Transfer experiment

Run `python3 tools/test_mood_map.py` with NumPy. The read-only resolver in
`tools/mood_map.py` accepts IDs from a validated index, verified conversion
pairs and a fresh scan of both music volumes. Its output is a proposed join
in memory. Normal sync and the player do not use it.

- Use Flint's `cache::content_key` on both sides. After a successful conversion,
  record the analysed source key and the resulting audio key together. Never
  infer a conversion from a filename, a metadata tag or the sync manifest's
  `tag` field. A direct analysis of the output takes priority.
- Rebuild from each complete scan. Retags and moves keeping the audio key
  still match. Deleted files and replacements with different audio drop out.
  Ignore ambiguous conversion pairs and conflicting paths. A partial scan
  must never replace the last complete mapping.
- Rank each resolved row once. Keep all matching locations in order, internal
  storage first, then SD, with relative paths sorted within each. Resolve the
  first playable location against the current player database at selection time.
  No database row IDs or absolute PC paths belong in the index.

Before enabling sync, specify persistence for conversion pairs, bind the map
to the index revision and mounted volumes, and test interrupted publication,
card swaps, case differences and database rebuilds on a player.
