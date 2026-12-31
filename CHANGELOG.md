# Changelog

## Unreleased

- **A backup is whole or it is not made.** A file or folder on the player that could not be read was
  left out without a word, and the short copy could push an older, complete one out. It is now
  reported and no copy is made. A restore checks every file of the copy before it writes any.
- **Likes by an artist whose name starts with `#`** (#1 Dads, for example) sync like any other. They
  were read as comments and left out.
- **A tab or a line break inside a tag** no longer makes a row Cinder cannot read.
- **Themes up to 4 MB** can be installed, as the player allows. The limit was 2 MB.

## 0.3.0 — 2026-12-26

### The window

- **A new layout.** Five places down the left side (Home, Library, Player, Look, Settings) replace
  the eight tabs. Every command keeps its place.
- **Home says what to do next**: one main button, a fill bar for the player and the card, and what
  else is waiting (plays to send, playlists changed on the player).
- **Cinder v0.5's colours**, light and dark, with orange kept for the one button that matters.
- **Themes have their own page** (Look ▸ Themes) instead of a button inside Palettes, and Wi-Fi and
  radio a tab of its own under Player.
- **The keyboard works everywhere**: Tab and Shift+Tab move, Enter or Space presses.
- **Backups and the queue.** A later Cinder saves its queue, your place in the song and the Shelf
  on the player; they are backed up with the rest. When nothing else has changed, the newest copy
  is updated instead of a new one being made, so older copies are not pushed out.
- **The check's tag and file findings have a table** (Library ▸ Check ▸ **Tags and files**): what,
  where and what is wrong, filtered by kind or by text. They were lines in a log. The lossless
  verdicts are one press away. The browser page shows the same table, and `flint lint --table`
  prints it, tab-separated.
- **The check works without FFmpeg**: it shows what it found in the tags and files, and the lossless
  side offers FFmpeg instead of the whole check stopping with an error.
- **Moods says what to do, on its own page.** Choose the music folder and the player there; one
  button is always the next step (set up, analyse, send).
- **FFmpeg installed with winget** is found without opening Flint again, and the Moods and Check
  pages show the line to type, with a **Copy** button.
- **Folders, drives, limits and the Wi-Fi drive address** are set in one place, under Settings.
- **A check's findings keep their own log**, on the Check page.
- **The window fits the screen**: it opens no larger than the desktop's work area, and can be as
  small as 900 × 580.
- **In the browser** (Linux and macOS) the pages follow the same layout and colours, and have a
  themes page.

### Syncing by itself

- **`flint watch`** copies new and changed music to a player you set up (`flint watch setup`) when
  its drive appears. Over Wi-Fi it copies only while the player says it is charging, which needs a
  later Cinder: for now, syncing by itself means USB. It only adds: removals, a first
  copy, a very large change and a half-missing music folder wait for **Copy**. An interrupted copy
  is finished next time. `status`, `stop`, `forget`, `--once`, and `autostart` for Windows. In the
  window it is one switch, **Settings ▸ Sync by itself**. *Tried on Windows with a stand-in player,
  not yet with a Walkman.*
- **One copy at a time.** A second Flint (window or command) asked to copy to the same drive now
  says so instead of copying beside the first.
- **`flint lint` reports more**: folders with no cover, the same song filed twice, playlist lines
  naming no file, and tracks with no lyrics. Report only.
- **Planning a copy is much faster with MP3s** that were never analysed: they are no longer read
  whole, twice, every time. 1000 made-up tracks: 9.6 s before, under 0.1 s now.

### Fixes

- **Likes are never removed because the player's list could not be read.** A damaged or missing
  `cinder_loved.tsv` (a reset player, or only the card connected) counted as "nothing liked", which
  unloved every track on Last.fm. The same for a cut-off reply from Last.fm and for Flint's own
  record of the last run. *Covered by tests.*
- **Likes are not removed when Last.fm leaves songs out.** A reply with its list missing, or one page of
  it, was read as "nothing more is loved". It now says so and changes nothing. *Covered by a test.*
- **Restoring the oldest backup works.** The safety copy made first deleted it. Files are now
  replaced whole, so a pulled cable cannot leave half of one. *Covered by tests.*
- **Flint keeps its record of what it copied** when that file is damaged: one bad line costs one song,
  and a file it cannot read stops the copy instead of being replaced. *Covered by tests.*
- **Plays are not lost while sending.** A play the player adds meanwhile stays in its log, one damaged
  row no longer stops the rest, and the list of refused plays is added to, not replaced. *Covered by
  tests.*
- **Playlists:** one saved with a byte order mark keeps its first song on the player, and taking one back
  keeps a `.bak` of the PC's copy whatever its encoding. *Covered by tests.*
- **An album folder renamed only in its capitals** is copied once, not on every sync. *Covered by a
  test on Windows.*
- **A drive given as its `MUSIC` folder** now works for plays, likes, themes and palettes. They
  are read from and written to the drive itself, not the `MUSIC` folder.
- **The library check says how many files it could not read**, instead of leaving them out.
- **The window** no longer leaves a blank strip when it first opens, or cuts headings short.

### Offline listening pilot

- **Moods and similar songs.** [Moods](docs/MOODS.md) analyses FLAC and MP3 recordings on the
  computer and writes a compact index for Cinder v0.5. **Set up** downloads the model once (35 MB,
  checked before it is used); FFmpeg reads the music, and nothing else needs installing: no
  Python. It reuses completed analysis after an interruption. Explore six moods, search, play a
  track and find similar songs, then check matches and send to the player over USB. The window's
  Library ▸ Moods, the browser's page of the same name and `flint moods` offer the same. Music and existing tags
  stay intact. **Settings ▸ Appearance and about ▸ Licences** and `flint licences` show the third-party licences.

### On the player

- **The backup holds more**: the radio stations, installed themes and the songs kept together
  (Cinder v0.5). Accounts and Wi-Fi networks stay out of it, since their files hold sign-ins and
  passwords.

### Palettes

- **Shared themes.** Look ▸ Themes (and `flint themes`) lists the themes in
  [cinder-themes](https://github.com/superwilso/cinder-themes) and installs one onto the player's
  `cinder_themes/`. Nothing is written until the name, the file names and the sizes check out, the
  files are downloaded into a temporary folder and renamed into place (a failed download leaves
  nothing), and a theme folder you already have is never replaced: the same one counts as
  installed, a different one is left alone and said so. *Tested against a stand-in download, not
  yet the live list (it holds no themes yet).*
- **The offline theme editor.** "Open the theme editor" (and `flint themes editor`) opens the
  editor in your browser. A release carries the one-file editor from the themes site, so it works
  with no internet; a build without it opens the editor's web page.

## 0.2.4 — 2026-10-28

### Sync

- **A folder with very long names no longer stops a sync over Wi-Fi.** Windows reads a player's
  Wi-Fi drive only up to 260 characters per path, so a folder holding a longer one could not be
  listed and the whole sync stopped. Now that folder is left as it is (nothing copied into it or
  removed from it) and Sync names it. Over USB nothing changes. *Tested over Wi-Fi to a Cinder
  player with a 303-character path.*
- **`--to` takes a Cinder player's Wi-Fi address** as its screen shows it,
  `http://192.168.1.50:8081/k3v9x2mq(-sd)`: Flint syncs to the player's memory and, for `(-sd)`,
  its SD card, with no drive letters to map first (Windows). In the window, paste it under
  Onto the player and press Use address. *The command was tested over Wi-Fi to a player; the
  window's field on the host.*

- **A copy is checked where it landed.** After each file, Sync reads its size on the player; one
  that is not what was written is reported as failed (and copied again next time) instead of
  counted as done. Windows' Wi-Fi drive can lose an upload without saying so, and on 11-17 that
  left songs empty on a player while Sync reported them copied.
- **32-bit FLACs are copied as 24-bit.** The player's decoder stops on a 32-bit frame (the track
  opens, then playback hangs), and `flint check` already listed such files. Now, when FFmpeg is
  installed, Sync re-encodes them at 24 bits on the way, with their tags and cover; the file in your
  library is not touched, and the next sync does not redo it. Without FFmpeg the file is copied as
  it is, as before, and Check still lists it. *Tested with FFmpeg 8.0.1 (a real 32-bit file becomes a
  24-bit copy with its tags); not yet played on a player.*

### Last.fm

- **A Cinder player can send its own plays.** `flint scrobble E:\ --player-sends` (and *Let a
  Cinder player send its plays over Wi-Fi* in the window) puts the Last.fm session on the player as
  `cinder_lastfm.txt`, so a Cinder player with Wi-Fi scrobbles without waiting for the PC. Off
  unless you tick it: anyone who can read the player's drive can then scrobble as you, as with
  Flint's own file, and deleting the file or revoking the session on last.fm stops it. Plays the
  player has sent itself (up to the time in `.scrobbler.log.lastfm`) are not sent twice: Send
  plays leaves them out and takes them out of the log. *Not yet run against a player.*

### A window on Linux and macOS

- **Flint opens a page in your browser** when it is double-clicked or run with no command (or as
  `flint gui`) on Linux and macOS. It has the window's pages (Sync, On the player, Check, Likes &
  plays, Settings) and runs Flint's own commands, showing what they print. It is served to this
  computer alone, at an address with a random key in it. Folders and switches are remembered in
  `page.json` beside Flint's other data. A test keeps every command and option on the page.
- **Copying waits for "Show what would happen"**: each go button runs only what was just shown,
  unchanged, and only if that ended without an error.
- **A macOS download**, `flint-macos`, for Apple silicon and Intel Macs.

### Fixed

- **`flint sync` on Linux and macOS without `--gb`** stopped with "could not read the free space":
  Flint only knew how to ask Windows. It now reads `df`.
- **`--gb auto`** gives one drive its free space while another has a limit (`--to E:\MUSIC --to
  F:\MUSIC --gb auto --gb 100`); until now the first `--gb` always went to the first drive.

### On the player

- **Wi-Fi and radio for a Cinder player.** On the player ▸ Wi-Fi and radio (and `flint player`)
  writes what a Cinder player with Wi-Fi reads from its internal memory: a network for it to join
  (taken in the next time Wi-Fi turns on), internet radio stations to add or remove, and the
  ListenBrainz token. It opens with what is already there. The page on Linux and macOS has it on
  its player tab, and shows the password and token as dots in its log. *A station added by
  `flint player` was read by Cinder 0.4.1 on a player; adding a network was tested on a folder only.*

## 0.2.3 — 2026-10-24

### The window does everything the command line does

- **Restore** (On the player ▸ Backup): step through the copies Flint takes on each read and put one
  back. It asks once before writing, and copies the player as it is first, like `flint restore`.
- **Fill in play counts** (Likes & plays): `flint stats --apply` — tracks the player never counted
  get their plays from `.scrobbler.log`, and histories follow albums that moved between drives.
- **Also write a Liked Songs playlist** (Likes & plays): `flint likes --playlist`.
- **Use at most … GB** on each drive (Sync): `flint sync --gb`.
- **Music Center folder…** (SensMe): `flint import --from`, for when Flint cannot find it.
- **The OK count lists the clean files** (Check): `flint check --all`.
- **Fetch lyrics** (SensMe): `flint lyrics --apply`.
- A test now lists every command and option in the usage text with its control in the window, or
  the reason it has none (`--jobs`, `--cache`, and the tools for working on Flint itself), so a new
  option fails the build until the window has it too.

### Checking

- **Tags that would look wrong on the player.** *Check the library* (and `flint lint`) now also reads
  the tags and lists albums that would show split on the player (a compilation with no album
  artist, files that disagree on the album artist or album), tracks with no number, and files with
  no artist or title. It needs no FFmpeg and changes nothing.
- **FLACs the player cannot play, before they are copied.** Check also lists FLACs wider than 24
  bits: the player's decoder stalls on them and Cinder skips them. Convert them to 24-bit first.

### Lyrics

- **Synced lyrics from LRCLIB.** `flint lyrics <library> --apply` asks LRCLIB (lrclib.net, free,
  no key) about each track with no lyrics to show as they are sung, and writes `Song.lrc` beside
  the track in the library, which the sync already carries to the player. A `.lrc` is never
  replaced; tracks whose tags hold synced lyrics are skipped, and tracks with plain lyrics in their
  tags take synced ones only. Tracks LRCLIB does not know are remembered, so a second run asks
  only about new music. A busy server is waited out (up to 50 seconds), then the run stops and
  carries on next time. In the window it is SensMe ▸ Fetch lyrics, with a bar and a Stop.

### The player

- **The player's health, and a report to paste.** *On the player* shows what Cinder's files on the
  drive say: the installed version and channel, whether the last start reached Cinder or why it
  handed over to Sony's player, the firmware, the library on each drive, FLACs the player cannot
  decode, and the system space left. **Copy a report** puts that and the end of both of Cinder's
  logs on the clipboard, for an issue.
- **A copy of what was made on the player, kept on the PC.** The playlists made on the player,
  likes, ratings and play counts, settings, palettes and the play log exist only on the player, so
  a reset or a format lost them. Each time the window reads the player it copies them into
  `backups` in Flint's data folder (only when something changed; the newest 20 are kept).
  `flint restore` lists the copies and puts one back, after copying the player as it is first.
  `flint backup` takes a copy by hand.

### Copying

- **Music already on the player is kept, not copied again.** A player filled by Sony-sync, or by a
  Flint whose `flint-manifest.tsv` was lost, used to get every file copied again on the first sync.
  A file already where Flint would put it, with the same audio and the same tags as the library's,
  is now kept and written into the manifest. Checking reads a FLAC's metadata only; an MP3's audio
  is read once. Files with SensMe data still to add are copied, since adding it rewrites the file.
  A file the library has under another path is still copied; moving it is the next step.
- **The health card reads Cinder's real log lines** (taken from a player's boot), and says how
  the last install or uninstall ended: finished, stopped and put Sony's player back, or cut short.
- **A shared song is not lost when its kept album does not fit.** For a song stored once for two
  albums, the other album's entry pointed at the kept file even when the kept album fitted on no
  volume, so the song went missing from both on the player. The other album now gets its own copy
  in that case. Removing either album from the library also ends the pairing at the next sync
  (now tested).
- **Choose which copy of a shared song is copied.** For a song stored once for two albums, Flint
  copied the file whose path sorts first, and that is the one Sony's player shows. **Swap** on its
  row in the window, or `flint shared <library> --keep-other N`, copies the other one instead.
- **A sync removes only what Flint put on the player.** It used to remove anything the plan did
  not place, so a first sync onto a player filled by Music Center or by hand planned to delete
  all of it. Flint now removes only files and playlists its manifest says it wrote, and copies of
  the library's own tracks. Everything else is listed under *On the player, not put there by
  Flint*, kept, and removed only if you tick it before Copy (`--also-remove <folder>` or
  `--also-remove '*'` on the command line). Their space is not counted as free until they are
  gone. Playlists Flint writes are now recorded in the manifest, so it knows them as its own.
- **An album is the folder that holds the music.** The unit kept together on one volume was the
  top-level folder, so in an `Artist/Album` library a whole discography had to fit on the player or
  the card, and was skipped when it fitted on neither. Each album folder now moves on its own; disc
  folders (`CD1`, `Disc 2`) stay with their album, and art in a subfolder (`Scans/`) goes with the
  album above it.
- **A song on two albums is copied once.** Flint finds the same recording in two album folders by
  its audio, not its tags, and asks: tick the pair in the window, or `flint shared <library> --yes N`.
  A ticked pair copies one file, and `flint-shared.tsv` on the player lists the other album's entry
  with its own tags, so Cinder shows the song on both albums. A "no" is remembered and not asked again.

### Palettes

- **The palette checker is held to the player's verdicts.** A shared set of palette files
  (`contracts/palettes/`) with the reason the player refuses each one; Flint must give the same
  reasons word for word, and Cinder's tests hold the player to the same list.
- **The palette shop opens faster on Windows.** Every file was fetched over a new WinHTTP session,
  so a shop of 200 palettes made 200 TLS handshakes. One session now serves the whole run and
  WinHTTP reuses its connection.

### Last.fm

- **Plays from a log with no header are sent at the right time.** The owner's player had lost the
  `#TZ/UNKNOWN` line at the top of `.scrobbler.log`, so Flint read the player's clock as UTC: in
  summer time every play reached Last.fm an hour late, and a play from 40 minutes earlier showed
  as 20 minutes in the future. Only `#TZ/UTC` now means UTC, and a log missing its header gets it
  back when Flint rewrites it.
- **Likes sync is no longer all or nothing.** Choose which way a run goes (both, to the player, to
  Last.fm), switch on *Only add, never remove*, and untick any single removal to leave that like where
  it is. On the command line: `--way player|lastfm`, `--add-only` and `--leave N`.
- **Plays Last.fm will never take stop being re-sent.** Last.fm refuses a play more than 14 days
  old, and Flint kept it in `.scrobbler.log` and sent it again on every run. Such plays now move
  to `.scrobbler.refused.log` beside it, each after a line saying why. Plays refused for any other
  reason stay in the log as before.

### Playlists and copying

- **Turning SensMe off no longer recopies the library.** With the SensMe box unticked, every
  track already on the player with SensMe data counted as out of date, so the plan listed the
  whole library "to copy" (4,606 files on the owner's player, for 33 that were new). A copy that
  has SensMe data now counts as in step when none is asked for.
- **A sync goes into the player's `MUSIC` folder.** Pointed at a drive (`E:\`), Flint mirrored
  into the drive itself: the albums landed beside `MUSIC`, where the player does not look, and the
  plan removed everything inside `MUSIC`. A drive that has a `MUSIC` folder is now synced into it,
  and the plan names that folder. Giving `E:\MUSIC` still works and means the same.
  - If an earlier Flint already mirrored into the drive itself (its manifest there names files),
    nothing changes for that drive. To switch, move the album folders and `flint-manifest.tsv`
    into `MUSIC` by hand; they are renames, not copies.
- **MusicBee playlists are read.** A `.mbp` file in the playlists folder goes to the player as an
  `.m3u8` of the same name, tracks in MusicBee's order. Where the folder holds both, the `.m3u8`
  is used. Auto-playlists (`.xautopf`) are rules, not lists, and are still not read.
- **Tagged copies are about twice as fast.** A copy that carries SensMe data was written 8 KB at a
  time, which over USB ran at 7 MB/s where a plain copy ran at 24. It is written 1 MB at a time
  now: 16 MB/s on an NW-A55 over USB 2.
- The window opened cropped on a scaled display until it was resized. It is sized for the
  display's scale as it opens.
- `flint sync` said "tracks" for a count that includes cover art and lyrics. It says "files", as
  the window does.

### One file to download

- Windows is now a single file, `flint-windows-x64.exe`. Double-clicked it opens the window; run
  with a command in a terminal it is the command line. `flint-cli-windows-x64.exe` and
  `sensme-helper-x86.exe` are no longer published.
- The SensMe helper is inside it and is written to Flint's data folder the first time an analysis
  runs. This also fixes analysis for anyone who followed the old instructions: the helper was
  published as `sensme-helper-x86.exe` but Flint looked for `sensme-helper.exe`.
- At an interactive `cmd` prompt the prompt returns before a command finishes; use
  `start /wait flint-windows-x64.exe ...`. Scripts and pipes are unaffected.

## 0.2.2 — 2026-10-05

### Ratings, play counts and playlists from the player

- **On the player** shows each album's stars and plays, as the player draws them, and counts the
  rated tracks, the tracks with a play, the smart playlists and the playlists made on the player.
  Reading still changes nothing. The log names each smart playlist with its rules, and each
  playlist.
- **Ratings follow their files.** The player keeps a rating and a play count under the file's
  path, so an album a sync moved between internal memory and the card used to show as unrated and
  unplayed. Now its history moves with it, at the end of every copy in the window and of
  `flint sync --apply`, and in `flint stats --apply`.
  - Only a file that is found on the other drive moves a row. With the card out, nothing moves.
  - A track that is on neither drive keeps its row, so the rating returns if the album does.
  - If the player has already played the moved copy, the two rows become one: the plays add up,
    the later date wins and the newer rating stands.
- **Take playlists back** appears on *On the player* when the player has changed a playlist.
  It writes each changed playlist to `From the player` inside your playlists folder, naming the
  files in your music folder, and only then takes the EDITED mark off on the player.
  - A sync does not send that folder back to the player.
  - A playlist of the same name already there that differs is kept beside the new one as `.bak`.
  - A playlist that cannot be written keeps its mark, so it is offered again.
- **`flint playlists <drive> [--to <PC folder>] [--library <music folder>] [--apply]`** does the
  same from a terminal. Alone, it lists the player's playlists and says which are EDITED.
- **`flint stats`** also lists the smart playlists with their rules.
- A sync never removes `cinder_stats.tsv`, `cinder_views.conf` or anything in `cinder_playlists`.
  This was already so; a test now holds it.
- New in `flint-core`: `views` (reads and writes `cinder_views.conf` as the player does) and
  `playlists` (the player's own playlists).

*Tested on a PC with folders standing in for the player's drives. Not yet run against a player.*

### Play counts from the player's history

- **`flint stats <drive> [--to <sd card>] [--apply]`** gives tracks the player has never counted
  their plays from the scrobble log on the player. Cinder starts every count at zero and does not
  read its own log; this fills that gap once. A count or a rating the player already has is never
  changed, and running it twice changes nothing the second time.
- Plays are matched on artist and title. A play whose artist and title belong to two files on the
  player is reported and not placed.
- The history is what is still in `.scrobbler.log`. Plays Flint has already sent to Last.fm and
  removed from the log are not counted, so seed before the first scrobble.
- New in `flint-core`: `stats`, which reads and writes Cinder's `cinder_stats.tsv` byte for byte.
  *Seeding is command line only.*

### Make and share palettes

- **Palettes ▸ New palette** opens an editor. Start from Cinder, Slate, Paper or Sony, give the
  palette a name and change its twelve colours, plus six more if it has an accent of its own. A
  preview shows day and night as the panel draws them. Under it, the player's verdict updates with
  every key, in the player's own words.
- **Save to folder** writes `<name>.palette` into the palettes folder and checks the folder. It
  only ever replaces the file it saved last. Any other file with that name is left alone.
- **Close** keeps the draft. **Your palette** opens it again.
- Choosing another starting point after you have typed colours asks for a second click before it
  replaces them.
- The player's reasons name colours the way the editor labels them: *Day dim text on Day
  background*.
- **Share…** opens the shared repository's form,
  [superwilso/cinder-themes](https://github.com/superwilso/cinder-themes), with the palette already
  filled in.
- **Shared palettes** lists every palette in the shared repository. Each row shows the palette by
  day and by night, as the player draws it, and says whether it is light or dark and whether it
  brings its own accent.
  - Type in the search box to narrow the list: part of a name, *light*, *dark* or *accent*.
  - **Install** puts one palette in the folder and, when the player's internal memory is chosen and
    plugged in, on the player too. Then pick it in *Settings ▸ Display ▸ Palette*. Without the
    player, the button says **Get** and Send takes it across later.
  - A row that needs nothing says **Installed** or **In your folder**. A file of the same name that
    is someone's own, in the folder or on the player, is never replaced, and its row says **Yours
    differs**.
  - **Get all** downloads every shared palette not already in the folder. **Open on GitHub** opens
    the gallery.
  - Every palette is checked with the player's rules before it is written.

### Lists scroll

Every table and log scrolls: Check's findings, the player's albums, the plays, the palettes, and
the Sync, SensMe and Last.fm logs.

- Scroll with the mouse wheel, drag the thumb, or click the track to move a page.
- The keyboard also works: Page Up, Page Down, Home, End and the arrow keys.
- A log follows its newest line. Scrolled up, it stays on the lines you are reading while more
  arrive, and End brings it back.
- "…and N more" is gone. Every row can be reached.

### The preview lists every removal

**Show what would happen** used to list the first 12 files a copy would delete and drop the rest
without saying so. Now it lists every removal, up to 1,500, plus the playlists it would remove, and
ends on the totals. Deleting is the one thing a sync cannot undo. `flint sync` without `--apply` had
the same gap, with 10 in place of 12: it now prints every removal, then `in all: N to copy, M to
remove`.

### One sync, two front ends

- `flint sync` and the window's sync were two copies of the same ~150 lines and had already
  drifted: the window could leave cover art and lyrics on the PC, the command line could not. Both
  now call one `sync::prepare`, and `flint sync --no-extras` is the window's extras switch.
- **Copy carries out the plan you were shown, or nothing.** The window's Copy planned afresh, so an
  album deleted from the library after **Show what would happen** was swept from the player without
  ever being listed. Copy now refuses when what it would copy or remove differs from the plan shown,
  and asks for Show again (audit E2).
- **Playlists read as M3U means them.** A relative line is taken from the playlist's own folder
  first (`../Album/01.flac` in `Library/Playlists/`), then from the library as before; a playlist
  saved in Windows' code page is read instead of failing the whole sync (audit E8).
- `lastfm.conf` is created owner-only rather than made so after it is written (audit E11).

### Fixed (audit 2026-10-01)

- **Scrobble times were off by your time zone.** Cinder writes its log with `#TZ/UNKNOWN`: the
  times are the player's own clock, which knows the time but not the zone, and the uploader is
  meant to convert them. Flint sent them as written, so every play landed an hour early or late in
  summer in the UK, and nine hours out in Japan. Flint now converts them with this PC's time zone,
  daylight saving included, and says so in the preview. A log that says `#TZ/UTC` goes out as
  written, as before.
- **Stop during Copy now stops.** The button was shown during a copy and changed nothing except
  the closing sentence, which said "Stopped early" after every file had been copied. Now the copy
  in hand finishes, the rest are left for next time, and no playlist is written that could name a
  track that is not there yet.
- **A copy that fails no longer leaves a hidden temporary file behind.** Its name started with a
  dot, so nothing found it again, and it held the space it took — on a full volume, which is
  usually why a copy fails. Files a pulled cable left behind are now swept by the next plan.
- **Planning a big library is fast.** Deciding which volume each album stays on compared every
  album with every file on the player. 4,000 albums took 36 seconds of CPU per volume, twice per
  sync. It now takes under a tenth of a second.
- **A plan no longer reads every MP3 in full.** The SensMe check worked out each track's audio key
  by hashing the whole file, on Plan and again on Copy, when the analysis cache already knew the
  answer from the file's size and date.
- With the same room on internal memory and the card, an album now goes to internal memory, as
  the code always said. It went to the card.

## 0.2.1 — 2026-09-28

### No terminal window

`flint-windows-x64.exe` is now the window alone, built for the Windows subsystem, so it opens with
no black console box behind it. The commands moved to their own download,
`flint-cli-windows-x64.exe`, which is the same program 0.2.0 shipped. FFmpeg and the SensMe
helper are started with `CREATE_NO_WINDOW`, so a check or an analysis does not flash a console per
file either.

### Jobs run side by side

0.2.0 ran one job at a time: while an analysis ran — hours, on a big library — every other button
was grey. Now each job says what it needs (the analysis cache, the player, the check results, the
palettes, the Last.fm account), and two jobs wait for each other only when they share one.

- During an analysis you can check FLACs, read the player, compare palettes, change the player's
  drives and sign in to Last.fm.
- **Show what would happen** and **Copy** still wait for an analysis, because the copies are tagged
  from its results. The button says so: *Available when analysing the library finishes.*
- Each page's footer shows its own job's progress, line and **Stop**; a page whose job is not
  running says what is, so the window never looks idle while the machine is not.
- Closing the window stops every job and closes when the last one has.

### Last.fm from the window

- **Settings ▸ Last.fm** takes the API key and shared secret (paste with Ctrl+V), with a **Get a key
  on last.fm** button that opens the page that makes one.
- **Sign in with Last.fm** opens last.fm in the browser; after *Yes, allow access* Flint picks up
  the session by itself (it asks every three seconds, for up to ten minutes, and **Stop waiting**
  gives up). The window never asks for the password. **Sign out** and **Change key** are beside it.
- **Likes & plays** gains **Send N plays**, **Compare likes** — what a likes sync would change, in
  both directions, written nowhere — and **Make N changes**, which carries that out.
- The code behind `flint scrobble` and `flint likes` moved into `flint-core` (`lastfm_sync`), so the
  window and the commands run the same thing. The commands print what they did before.

### Check can filter

Click a verdict's count to list only those files, and type in the filter to narrow by artist,
album, file name or reason (case does not matter). **Show all** clears both.

### Fixed

- **Paths and the big figures drew in the wrong font** on Windows: the window made no GDI font for
  either face, so they took whatever font the text before them had used.
- A job that failed showed its message box from inside the window's state, and a repaint while the
  box was up could close Flint. The box now opens after the state is put down.

## 0.2.0 — 2026-09-28

### The window has pages

The window is now seven tabs — **Sync · On the player · Check · SensMe · Likes & plays · Palettes ·
Settings** — from the 2026-09 redesign shared with Cinder.

- **Sync** is the window 0.1 was: the folder, the player's drives with their capacity bars, the plan,
  the copy. It is the only page that writes music to the player, and the only one with anything
  orange on it.
- **On the player** reads each drive and lists its albums, marking the ones Flint put there (from
  `flint-manifest.tsv`) and the ones something else did, with totals for both.
- **Check** runs `flint check` and shows the verdicts as counts (LOSSY, SUSPECT, UPSAMPLED, PADDED,
  DAMAGED, OK) and as a table of files, each with the reason.
- **SensMe** holds Analyse library and Import Music Center, with their progress.
- **Likes & plays** shows the plays in the player's `.scrobbler.log`, newest first, and how many
  songs are liked on it. Sending still happens with `flint scrobble` and `flint likes`.
- **Palettes** checks a folder of `.palette` files on the PC with Cinder's own readability rules —
  the same contrast floors the player applies — and sends the ones that pass. Each palette is a row
  with its colours, where it stands (NEW, CHANGED, ON, ON THE PLAYER, BUILT IN, REFUSED) and, for a
  refused one, the first reason, which is the one to fix first. **Check** writes nothing; **Send**
  copies only what the check called new or changed, never a refused file, through a temporary name
  and in lower case (the player's id for a palette is its lowercased name).
- **Settings**: Theme (Light, Dark or System), the music and playlist folders, where the analysis
  cache is, and whether Last.fm is set up.

### Remembers where things are

The folders (the palettes folder too), the two switches and the theme are kept in `gui.conf` beside
the analysis cache, so the window opens where it was left instead of asking for the music folder and
the drive every time.

### Fixed

- **The outlined buttons did nothing.** Analyse library, Import Music Center, Check FLACs, and the
  playlist folder's Choose… and Clear were drawn, lit up under the hand cursor, and ignored the
  click: the hit test only answered filled buttons and checkboxes.

### For developers

- `flint gui-preview --state` draws every page: `player`, `check`, `sensme`, `likes`, `palettes`,
  `settings`, alongside the Sync states.
- CI draws every state, not only the five Sync ones.
- **`tools/release.sh vX.Y.Z` cuts a release**: one run prepares it (version, changelog, window
  pictures, every gate), you commit, and a second run pushes, tags, waits for the workflow and
  prints the release page. The release page's *What's new* is now the version's CHANGELOG section.
- Tests cover every page at three window sizes: every control answers at its centre, none overlap,
  nothing is drawn off the window, and only Sync carries the accent.

## 0.1.0 — 2026-09-21

First release: `flint sync`, `scan`, `import`, `check`, `inspect`, `tag-copy`, `analyse`, Last.fm
(`lastfm`, `scrobble`, `likes`), and the window.
