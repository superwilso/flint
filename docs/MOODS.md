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
