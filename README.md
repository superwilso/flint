# Flint

PC companion for the Sony NW-A50-series Walkman and [Cinder](https://github.com/superwilso/Cinder).
Copies your library to the player, adds Sony's **SensMe** mood and tempo data to the copies, and
syncs scrobbles and liked songs with Last.fm. It never modifies the files on your PC.

**Status:** usable, still young. Latest release: [v0.2.4](https://github.com/superwilso/flint/releases/latest)
(Windows, Linux and macOS, SHA-256 sums and build attestations on the release page). `main` may be ahead;
see *Unreleased* in [`CHANGELOG.md`](CHANGELOG.md). Replaces the Python `Sony-sync` tool.

## Getting started

1. From [Releases](https://github.com/superwilso/flint/releases/latest), download
   `flint-windows-x64.exe`. It is the only file you need.
2. Connect the Walkman as a USB drive and run `flint-windows-x64.exe`.
3. On **Home**, choose your music folder and the player's drive (and its card, if any).
4. Press **Show what would happen**. Nothing is written yet.
5. Press **Copy to the player**.

**Linux and macOS:** download `flint-linux-x64` or `flint-macos`, make it runnable (`chmod +x`), and
run it with no command. It opens the same pages in your browser, served to this computer only; keep
its terminal open while you use them. Give the player as the folder it is mounted at (*Find it*
looks under `/media`, `/run/media`, `/mnt` and `/Volumes`); Flint copies into its `MUSIC` folder.
On a Mac, the first run needs a right-click ▸ Open, because the download is not signed. SensMe
analysis needs Windows; SensMe tags already in your files (Music Center's) are still copied.

Everything the window does is also a command, and every command has its place in the window (a
test keeps the two in step): run the same file from a terminal with a command after it (Linux: `flint-linux-x64`, macOS: `flint-macos`). At a `cmd` prompt, `start /wait flint-windows-x64.exe ...`
makes the prompt wait for it.

## SensMe

The Walkman builds SensMe channels from an analysis tag in each file. Sony's Music Center writes that
tag into your PC files, which can grow each one by close to a megabyte. Flint instead:

- runs Sony's own engine (`MMLib11.dll`, installed with Music Center for PC) once per track and
  caches the result, about 6 KB each;
- writes it only into the copy on the Walkman, in the same containers Sony uses (FLAC `SMFM` block,
  MP3 `GEOB` frame).

The player's own scanner does the rest, so it works on stock firmware as well as Cinder. Flint does
not ship Sony's engine: SensMe analysis needs Music Center installed on the same PC. Nothing else in
Flint does.

**Already using Music Center?** Tags already in your files are used as-is, and `flint import` reads
Music Center's own analysis cache (read-only). Either way the Walkman copy carries only the ~6 KB
the player reads. Full comparison: [`docs/MUSIC_CENTER.md`](docs/MUSIC_CENTER.md).

## The window

![Flint's window](docs/window.svg)

Five places down the left side. **Home** is the one most visits need: what is new, whether it
fits, and the button that copies it.

| Place | Pages | What they do |
|---|---|---|
| **Home** | | **Show what would happen** plans the copy (what's added, removed, tagged, and whether it fits); **Copy to the player** then does exactly that. Says what else is waiting: plays to send, playlists changed on the player. |
| **Library** | Check | Finds FLACs that aren't really lossless (**Lossless**), and what would look wrong or be missing on the player: tags, covers, lyrics, duplicates, playlists (**Tags and files**). Press a card or type to filter. Without FFmpeg only the second is checked. |
| | Moods | Moods and similar songs for Cinder v0.5. The page asks for what is missing (music folder, FFmpeg, the model, the player), one step at a time. |
| | Lyrics and SensMe | **Fetch lyrics** gets synced lyrics from LRCLIB. SensMe analyses the library, or imports Music Center's results (**Music Center folder…** when Flint can't find it). |
| **Player** | Music | What's on each drive and whether Flint put it there, with the ratings and play counts the player keeps. |
| | Plays and likes | Sends scrobbles to Last.fm and syncs liked songs (optionally as a Liked Songs playlist too). **Fill in play counts** gives tracks the player never counted their plays from the scrobble log. |
| | Playlists and backup | **Take playlists back** brings playlists you changed on the player to the PC. Steps through the copies of the player's playlists, likes and settings that Flint takes on each read; **Put back** restores one. **Copy a report** for an issue. |
| | Wi-Fi and radio | Networks to join, radio stations and the ListenBrainz token for a Cinder player with Wi-Fi. |
| **Look** | Themes | Shared Cinder themes from [cinder-themes](https://github.com/superwilso/cinder-themes), installed in one press, never replacing a theme you already have. Opens the theme editor, which a release carries so it works offline (`flint themes`, `flint themes install <id> <volume>`, `flint themes editor`). |
| | Palettes | Makes Cinder colour palettes, checks them with Cinder's own rules and sends the ones that pass. **Shared palettes** searches the shared ones, shows each by day and night, and installs one. |
| **Settings** | | Folders, drives and **GB limit** (keeps room free on a drive), what goes on the copies, the Wi-Fi drive address, the Last.fm account, light or dark, the analysis cache and licences. |

Everything is reachable from the keyboard: Tab and Shift+Tab move, Enter or Space presses.

![The Palettes page](docs/window-palettes.svg)

![Making a palette](docs/window-palette-new.svg)

![The shared palettes](docs/window-palette-shop.svg)

Only **Home** writes music, and **Copy** is only offered for a plan you've just seen. Changing a
setting withdraws it until you look again. Each drive shows a bar: used, this copy, free.

Jobs run side by side, so a long analysis doesn't lock the window. Two jobs wait for each other only
if they share something (the cache, the player, Last.fm), and a greyed button says what it's waiting
for. Planning and copying wait for a running analysis, since the copies carry its results.

Light or dark follows Windows unless you pick one under Settings ▸ Appearance and about (or run
`flint gui --light` / `--dark`).

![Flint's window, dark](docs/window-dark.svg)

The window is drawn with no UI toolkit. Its layout is plain Rust, so the pictures here are rendered
by Flint itself:

```
flint gui-preview window.svg --state planned     # fresh, ready, working, done, scanning
flint gui-preview window-dark.svg --state planned --dark
flint gui-preview check.svg --state check        # findings, filtered, player, backup, radio, sensme, moods, moods-setup, likes, palettes,
                                                 # palette-new, palette-shop, themes, setup, about, settings, signed-in
```

## Copying a library

```
flint scan "D:\\Music"                                                    analyse once
flint sync "D:\\Music" --to E:\\ --to F:\\ --playlists "D:\\Playlists"          dry run
flint sync "D:\\Music" --to E:\\ --to F:\\ --playlists "D:\\Playlists" --apply  copy
```

- The music goes into the drive's `MUSIC` folder when it has one, which is where a Walkman looks.
  The plan names the folder it will write to and sweep.
- A sync removes only what Flint put there. Anything else in that folder is listed as kept; tick
  it in the window, or add `--also-remove <folder>` (`'*'` for all), to remove it with the copy.
- An album is the folder that holds the music, with any `CD1`/`Disc 2` folders in it. Albums move
  as a unit and are never split between internal memory and the card. Albums that share
  a playlist stay on the same volume, and an album already on a volume stays there.
- The same recording on two albums (an album and a best-of, a single and its album) is found by
  its audio. Tick it in the window, or answer `flint shared "D:\\Music" --yes N`, and the sync copies it
  once. Cinder lists it under both albums from `flint-shared.tsv`. Sony's player shows the kept copy;
  **Swap** in the window (or `--keep-other N`) keeps the other one.
- `--playlists` reads `.m3u`, `.m3u8` and MusicBee `.mbp` files; each reaches the player as an
  `.m3u8`.
- Each volume is filled to its free space minus 0.5 GB; `--gb N` sets a budget instead.
  `--no-sensme` copies without tagging.
- Cover art and lyrics (`.jpg`, `.png`, `.lrc`) in an album folder are copied with it;
  `--no-extras` leaves them on the PC. Flint never deletes artwork it didn't put there.
- `flint lyrics "D:\\Music" --apply` asks [LRCLIB](https://lrclib.net) for synced lyrics for each
  track that has none to show as they are sung, and writes `Song.lrc` beside `Song.flac` in the
  library, where Cinder and MusicBee look and where the next sync picks it up. It never replaces a
  `.lrc`, skips tracks whose tags already hold synced lyrics, and remembers the tracks LRCLIB does
  not know so the next run does not ask again. Without `--apply` it only counts them. In the window: Library ▸ Lyrics and SensMe ▸ Fetch lyrics.
- Copies are written to a temp file and renamed, so an interrupted copy leaves the old file or the
  new one, never half of one. `flint-manifest.tsv` on each volume records what each copy came from.

## Syncing by itself

`flint watch` stays running and copies new and changed music to your player when it is plugged in
by USB. Over Wi-Fi it copies by itself only while the player is charging, which today's Cinder
cannot report: **for now, syncing by itself means USB.** Turn it on in the
window with **Settings ▸ Sync by itself**, or here, once, with the player connected:

```
flint watch setup "D:\Music" --to E:\ --to F:\ --wifi "http://192.168.1.50:8081/abcd2345(-sd)"
flint watch                    stay running
flint watch --once             look now, and end
flint watch status             what it last did
flint watch stop               end the one that is running
flint watch forget             undo the setup
flint watch autostart on       start it when you sign in (Windows; elsewhere it prints what to add)
```

Leave out the folder, the drives or `--playlists` and it follows what you chose in the window. Setup
puts a small `flint-pair.txt` on each drive, and Flint never writes by itself to a drive without it,
so another stick under the same letter is left alone.

**It only adds.** These wait for you to press **Copy** in the window, and are said in
`flint watch status`: removing anything; the first copy to a player; more than 500 files or 10 GB at
once; and a music folder that is missing, empty or short of many of the songs already on the player.
It also leaves alone a song you deleted on the player, a file there that Flint did not write, and a
playlist that would lose a track.

It waits and tries again by itself when the card is out, the player is on USB storage, another Flint
is copying, or the cable or Wi-Fi drops; what had arrived is not copied again. With nothing new in
your folder it does not touch the player at all, so it does not keep its Wi-Fi awake. It looks at
the folder every five minutes, so a copy starts within seconds of plugging in, or within a few
minutes if the music was only just added. It does not keep the PC awake. Its log (`watch.log`) is in
Flint's data folder and stays under 512 KB.

**Over Wi-Fi** (needs a later Cinder that says whether it is charging): give the player a fixed
address in your router, or set up again when it changes, and keep *Share the drive* on. Flint asks
the player, and copies only if it says it is charging; it stops if the charger is pulled. A player
that cannot say is asked once after your music changes, never on a timer. A mounted share or mapped
drive letter counts as Wi-Fi, not as a cable; Linux and macOS need one, as they cannot open the
address themselves. If Flint was not given the player's Wi-Fi address (`--wifi`, or **Use address**
in the window), a mapped drive is never synced by itself. **Copy** and `flint sync` over Wi-Fi work
as before.

## Scrobbles and liked songs

The Walkman has no network, so it writes files and Flint carries them.

**In the window:** Settings ▸ Last.fm account. **Get a key on last.fm** opens the page that makes an API key
(any app name, no callback URL). Paste the key and secret, **Save**, then **Sign in with Last.fm**
and approve in your browser. Flint never sees your password. Then use Player ▸ Plays and likes.

**From a terminal:**

```
flint lastfm key <api-key> <api-secret>     once — https://www.last.fm/api/account/create
flint lastfm login <your-username>          once — exchanges the password for a session key
flint lastfm status

flint scrobble E:\                          show what would be sent
flint scrobble E:\ --apply                  send it

flint likes E:\ F:\                         show what would change, both ways
flint likes E:\ F:\ --apply --playlist      apply, and write Liked Songs.m3u8
flint likes E:\ --way player               only Last.fm's changes, onto the player (or --way lastfm)
flint likes E:\ --add-only                 add likes, never remove one
flint likes E:\ --apply --leave 2          make every change except removal 2 of the list
```

**Scrobbles.** Cinder writes an Audioscrobbler `.scrobbler.log` at the root of the player. Flint
sends the plays in batches of 50 and removes only the rows Last.fm accepted. Rejected or unreadable
rows stay, with the reason printed. The player's clock has no time zone, so the log says
`#TZ/UNKNOWN` and Flint converts each time to UTC with this PC's time zone before sending it.

**Liked songs.** Cinder exports `cinder_loved.tsv` and reads `cinder_liked_import.tsv`. `flint likes`
syncs these with your Last.fm loved tracks in both directions. It remembers the last state of each
side (`likes-state.tsv`) so it can tell an unlike from a new like:

- the first run only adds, never removes;
- a player that isn't connected causes no removals;
- a track changed on both sides keeps the like.

A run can go one way only (*To the player* or *To Last.fm* in the window). The side it doesn't
write keeps what it has, and its changes wait for the next run that does. *Only add, never remove*
stops every removal. Each removal in a comparison is listed and ticked; untick one, or use `--leave N`,
to leave that like where it is this run.

Tracks match on artist and title, ignoring case, `feat.` credits and remaster/edition suffixes. Live,
remix, acoustic and demo versions stay separate. `--playlist` also writes `Liked Songs.m3u8` per
volume (off by default: it reads every file's tags over USB).

Network calls use the OS's own TLS (WinHTTP on Windows). Only a session key is stored, in
`lastfm.conf`; revoke it at last.fm/settings/applications.

## Ratings, play counts and the player's own playlists

Cinder keeps three things on the player that Sony's database has no place for: star ratings and
play counts (`cinder_stats.tsv`), smart playlists (`cinder_views.conf`) and the playlists you make
on the player (`cinder_playlists`). A sync never removes any of them.

**Health.** *Player ▸ Playlists and backup* shows what Cinder's own files on the drive say about the last
start (version, firmware, library size, system space), and **Copy a report** puts that with the end
of the player's logs on the clipboard, for an issue.

**A copy on the PC.** Each time the window reads the player, it copies what the player keeps for
itself (those three, the likes, the settings, the palettes and themes, the radio stations, the songs
kept together and `.scrobbler.log`) into `backups` in Flint's data folder, unless nothing has changed
since the last copy. The newest 20 are kept. A Cinder that saves its queue, your place in the song
and the Shelf (`cinder_state.conf`) gets those copied too. They change all the time, so when nothing
else has changed the newest copy is updated instead of a new one being made. Accounts and Wi-Fi networks are left out: their files
hold sign-ins and passwords. After a
reset or a format, `flint restore E:\` lists them and `flint restore E:\ "<name>" --apply` puts one
back; it copies the player as it is first, so the restore can be undone. `flint backup E:\` takes a
copy by hand.

**In the window**, *Player ▸ Music* shows each album's stars and plays, and counts the rated and
played tracks; *Playlists and backup* counts the smart playlists and the playlists made on the player.

```
flint stats E:\ --to F:\                     show ratings, counts and smart playlists
flint stats E:\ --to F:\ --apply             seed play counts, and move history with moved albums

flint playlists E:\                          list the playlists made on the player
flint playlists E:\ --to "D:\Playlists\From the player" --library "D:\Music" --apply
```

**Ratings follow their files.** The player keeps a rating under the file's path. When a sync
moves an album between internal memory and the card, its ratings and play counts move with it; the
window and `flint sync --apply` do this at the end of every copy. A track that is on neither drive
keeps its row, so its rating returns if the album does. With the card out, nothing is moved.

**Play counts from history.** `flint stats --apply` gives tracks the player has never counted
their plays from `.scrobbler.log`. A count or rating the player already has is never changed.

**Playlists changed on the player.** Cinder marks a playlist it has changed as EDITED until a PC
has taken it. **Take playlists back** (or `flint playlists --to`) writes each changed playlist to
the PC, naming the files in your music folder so any player can open it, and only then takes the
mark off. The window puts them in `From the player` inside your playlists folder; a sync does not
send that folder back, so the player does not end up with two copies. A file of the same name
already on the PC that differs is kept beside the new one as `.bak`.

## Wi-Fi and radio for a Cinder player

A Cinder player with Wi-Fi reads three files from its internal memory, and Flint writes them:
networks to join (`cinder_wifi.txt`, taken in the next time Wi-Fi turns on, then deleted), internet
radio stations (`cinder_radio.txt`) and the ListenBrainz token (`cinder_listenbrainz.txt`).

**In the window:** Player ▸ Wi-Fi and radio.

**From a terminal:**

```
flint player E:\                                      list what is there
flint player E:\ --wifi "Home|password"               a network for the player to join
flint player E:\ --radio "Groove Salad|https://ice.somafm.com/groovesalad"
flint player E:\ --remove-radio 3                     by the number the list shows
flint player E:\ --listenbrainz <token>               from listenbrainz.org/settings ("" removes it)
```

The password and the token sit on the player's drive as plain text, as Cinder needs them.

## Checking for fake FLACs

`flint check` flags FLACs that aren't the lossless audio they claim to be. Needs FFmpeg only.

```
flint check "D:\Music"            every FLAC under a folder
flint check track.flac --verbose  one file, with its spectrum
```

| Verdict | Meaning |
|---|---|
| `LOSSY` | Audio cuts off at a lossy encoder's lowpass |
| `SUSPECT` | Cuts off between 19.5 and 21 kHz: a high-bitrate encode, or just the master |
| `UPSAMPLED` | 88.2 kHz or higher with nothing above CD/DAT bandwidth |
| `PADDED` | 24-bit file using only 16 bits |
| `DAMAGED` | FFmpeg reported decode errors |

![The Check page](docs/window-check.svg)

Tested on transcodes of four albums: MP3 128 and 320, Opus 160, upsampled and bit-padded copies were
all caught; Vorbis q6 1 of 4; LAME V0 and AAC 256 none (they keep content up to ~22 kHz). No
originals were flagged. A clean result isn't proof, and `SUSPECT` isn't an accusation. Results are
cached by audio content, so moved or retagged files aren't decoded again.

**Tags.** The same check, and `flint lint "D:\\Music"`, reads every FLAC's and MP3's tags and lists
what would look wrong on the player: an album folder that would show as several albums (a
compilation with no album artist, or files that disagree), tracks with no number, and files with no
artist or title. Fix them in your tagger before the copy.

`flint lint "D:\\Music" "D:\\Playlists"` also lists folders with no cover, the same song filed
twice, playlist lines that name no file, and tracks with no lyrics. It changes nothing. `--table`
prints one finding a line (what, where, what is wrong, tab-separated), worst first.

## Layout

| Crate | Contents |
|---|---|
| `flint-core` | FLAC/ID3v2 read and write, the SensMe chunk format, decode → engine pipeline, Music Center import |
| `flint` | The program: the window with no arguments, the command line with a command |
| `flint-gui` | The window: layout in plain Rust, painted with GDI on Windows or written as SVG anywhere |
| `sensme-helper` | 32-bit Windows helper that loads Sony's 32-bit engine |

## Building

```
cargo test
cargo build --release --target i686-pc-windows-gnu -p sensme-helper
FLINT_HELPER_EXE=$PWD/target/i686-pc-windows-gnu/release/sensme-helper.exe \
    cargo build --release --target x86_64-pc-windows-gnu -p flint --features embed-helper
```

Without `--features embed-helper`, Flint looks for `sensme-helper.exe` beside itself.

Both Windows targets cross-compile from Linux with mingw-w64.

## Releasing

```
tools/release.sh v0.2.0 --dry-run     show what would change
tools/release.sh v0.2.0               1st run: prepare, then commit the diff it lists
tools/release.sh v0.2.0               2nd run: push, tag, wait for CI, print the release page
```

The first run bumps the version, moves *Unreleased* in `CHANGELOG.md` into the new version (that
section becomes the release notes), updates the README link, redraws the window pictures and runs
every gate. It never commits. A tag with a suffix (`v0.2.0-rc1`) publishes as a pre-release.

## Licence

MIT. Sony's engine is not part of this repository and is not redistributed.
