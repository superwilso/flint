# Offline moods

Flint listens to your music on the computer and sorts it into six moods, with similar songs for
each track. Cinder v0.5 reads the result over USB. Your music, its tags and SensMe data are not
changed, the model never runs on the player, and a normal sync leaves Moods alone.

Open **Library ▸ Moods**, in the window or in the browser. The one orange button is always the next
step: choose your music folder, get [FFmpeg](https://ffmpeg.org/download.html) (on Windows also
`winget install Gyan.FFmpeg`), set up, analyse, choose the player, send.

## Set up

Press **Set up**, once. It downloads the model (35 MB) from
[Vibe-Embed](https://huggingface.co/Divi19/vibe-embed) on Hugging Face, checks it and puts it in
the `moods` folder of Flint's data folder (Windows: `%LOCALAPPDATA%\Flint\moods`). Nothing is
downloaded unless you press it. From a terminal: `flint moods setup`.

## Analyse

Choose your music folder on the page (the same one as **Home**), then press **Analyse new music**. Expect roughly 30 songs a
minute, so a large library takes hours. You can cancel and carry on later: finished songs are
kept, and the last complete result stays in use until a new one is whole. **Rebuild** analyses
everything again.

A recording under two seconds is left out; the first ten minutes are used. One file that
cannot be read stops the new result from replacing the old one, and Flint names it.

## Explore

**Explore moods** opens a page with the six lists, search, playback and similar songs. Keep that
page to yourself: it holds the full paths of your files.

## Send

Connect the player as USB storage and choose its internal drive (and card) on the page. **Check
player** says how many songs match; **Send to player** sends. Eject safely, then use
Places ▸ Moods on Cinder, or Similar songs in Song info. Send again after you add, replace or move
music on the player.

## Remove

**Remove from player** deletes the Moods files Flint put there. **Clear PC cache** deletes the
saved analysis on the computer; the model, the result and your music stay.

## From a terminal

```sh
flint moods setup
flint moods Music --out trial.mood                  # or --list tracks.txt, one path per line
flint moods preview trial.mood Music                # add --explore for the page
flint moods send trial.mood --internal /media/player --sd /media/card          # check only
flint moods send trial.mood --internal /media/player --sd /media/card --apply
```

`--jobs N` (1 to 8, default 2) sets how many songs are analysed at once, each on one core;
`--cache dir` keeps the data somewhere else (`flint moods setup --cache dir` puts a model there);
`--model file` uses a copy of the model from elsewhere. `flint local-moods
setup|analyse|rebuild|explore|send|remove|clear` is what the window runs.

## For developers

`cargo test --workspace` covers the index and cache formats, ranking, the download, interrupted
publication, cancellation and matching. Set `FLINT_MOOD_MODEL` to the downloaded model to also
compare the engine with vectors made by the original Python. On a small selection, Cinder's
`cargo run -p cinder-core --example mood_review -- file.mood --more` prints what the player would.
