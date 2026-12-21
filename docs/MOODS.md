# Offline mood analysis pilot

Flint analyses FLAC and MP3 recordings on the computer. Cinder v0.5 reads a small
index and a file map over USB. Music, legacy SensMe tags and chorus data stay intact.
The model never runs on the player. Normal sync does not start analysis or publish Moods.

## Try the desktop controls

Use Moods on Windows or Offline moods under Check in the browser. Choose the library
in Sync. Install the optional assets below as `mn20.onnx` and `presets.npy` in the
`moods` folder under Flint's cache. On Windows this is `%LOCALAPPDATA%\Flint\moods`.
Flint looks for a Python environment in its `runtime` subfolder, then uses system Python.

1. Analyse new music reuses complete vectors. Rebuild analyses the selection again.
2. Explore moods opens a private HTML report with six lists, search, local playback
   and Similar songs. Keep the report private because it contains absolute file paths.
3. Connect USB storage. Choose internal storage first and the optional card second.
   Check player reports how many recordings match. Send to player rescans and publishes.
4. Eject safely. Use Places ▸ Moods on Cinder or Similar songs in Song info.
5. Remove from player deletes the managed index files. The card marker remains.
   Clear PC cache removes reusable vectors only. Index, report and music stay in place.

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
yield one row. On a successful conversion Flint can record a verified source and output key pair
in `moods/conversions.tsv`. A direct match wins. Ambiguous pairs do not match.
For earlier conversions without a pair, analyse the resulting audio separately.

## Preview and transfer

```sh
flint moods preview trial.mood Music
flint moods preview trial.mood Music --explore
flint moods send trial.mood --internal /media/player --sd /media/card
flint moods send trial.mood --internal /media/player --sd /media/card --apply
```

For ten neighbours append `--seed` and a 32-digit hexadecimal recording ID to
the text preview. The graphical preview is written to `moods/explore.html`.
The top tenth of playable recordings belongs to each mood, rounded down, with
at least ten if available. A song can occur in several moods.

Omit `--sd` for internal storage alone. Supply drive roots containing MUSIC.
Without `--apply`, send only checks. Flint reads the audio keys again on each
run and matches copies on both drives. It writes a random `cinder_moods.id`
marker on the card and two alternating slots in `cinder_moods` on internal storage.
Each slot pairs the index with a checksummed UTF-8 map of recording keys to
volume, size and MUSIC-relative path. Flint verifies both files before switching
the one-byte `current` selector. The player prefers internal copies and ignores an
unrecognised card. Run send again after replacing or moving music, including a
same-size replacement at the same path.

The desktop actions use `flint local-moods analyse|rebuild|explore <folder>`,
`flint local-moods send <internal> [card] [--apply]`, `flint local-moods remove
<internal> --apply` and `flint local-moods clear --apply`.

## Check the output

From Cinder's player workspace run
`cargo run -p cinder-core --example mood_review -- /path/to/sample.mood --more`
on a small selection. This shows six independent top tens and ten similar
recordings per seed. Omitting `--more` prints five neighbours. Printing all
seeds takes quadratic time. The versioned index format is in Cinder's v0.5 plan.

Run `cargo test --workspace` for file identity and CLI checks. Run
`python3 tools/test_moods.py` with NumPy for cache recovery and cancellation tests.
No music or model is required for those tests.

Run `python3 tools/test_mood_transfer.py` for ranking, interrupted publication,
cancellation and conversion matching. The earlier read-only mapping experiment
has its own checks in `tools/test_mood_map.py`.
