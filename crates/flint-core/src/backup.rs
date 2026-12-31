//! A copy of what the player keeps for itself, taken whenever the window reads the player (audit
//! G1.1).
//!
//! The player's internal memory holds the only copy of what was made on it: the playlists, the
//! likes, the ratings and play counts, the settings, the palettes and the play log. A reset, a
//! format or a restore of the whole player loses them. Each read copies them into a dated folder
//! under Flint's data folder, `backups/<YYYY-MM-DD HHMMSS>/`, unless nothing has changed since the
//! newest one. [`restore`] puts one back, and takes a copy of the player as it is first, so a
//! restore can itself be undone.
//!
//! One file is different. A Cinder that saves its queue, the place in the song and the Shelf in
//! [`STATE`] rewrites it all the time, and a copy for every change would push every other copy out.
//! So when it is the only thing that differs from the newest copy, it is refreshed inside that copy.
//! Never inside a copy that undoes a restore.
//!
//! What counts: every `cinder_*.conf` and `cinder_*.tsv` at the top of the drive, the radio
//! stations, the songs kept together, `.scrobbler.log`, and the `cinder_playlists`,
//! `cinder_palettes`, `cinder_themes` and `Art` folders. Logs, probe output and marker files are
//! left out; the music is the library's. So are `cinder_lastfm.txt`,
//! `cinder_listenbrainz.txt` and `cinder_wifi.txt`: they hold sign-ins and network passwords, which
//! do not belong in twenty copies on a PC.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "backups";
/// How many copies are kept; the oldest go first.
pub const KEEP: usize = 20;
/// Where a later Cinder keeps the queue, the place in the song and the Shelf.
pub const STATE: &str = "cinder_state.conf";
/// In a copy that undoes a restore: nothing is ever written into it again.
const UNDO: &str = ".undo";
const DIRS: [&str; 4] = ["cinder_playlists", "cinder_palettes", "cinder_themes", "Art"];
/// Files wanted by name: no pattern takes every `.txt`, because an account's sign-in is one.
/// `glue5.conf` is Cinder v0.5's songs kept together.
const FILES: [&str; 3] = [".scrobbler.log", "cinder_radio.txt", "glue5.conf"];

fn wanted_file(name: &str) -> bool {
    FILES.contains(&name) || (name.starts_with("cinder_") && (name.ends_with(".conf") || name.ends_with(".tsv")))
}

/// The player's own files on `drive`, as paths relative to it with `/`, sorted.
///
/// All of them or an error: a list with files silently left out would be saved as a whole copy and
/// push an older, complete one out. A folder is taken as absent only when the drive's own listing,
/// read without fault, does not hold it.
pub fn files_on(drive: &Path) -> io::Result<Vec<String>> {
    let mut out = Vec::new();
    let mut top = Vec::new();
    for e in fs::read_dir(drive).map_err(|e| unreadable(drive, e))? {
        let e = e.map_err(|e| unreadable(drive, e))?;
        let name = e.file_name().to_string_lossy().into_owned();
        if wanted_file(&name) && e.file_type().map_err(|err| unreadable(&e.path(), err))?.is_file() {
            out.push(name.clone());
        }
        top.push(name);
    }
    for dir in DIRS {
        // The player's drive is FAT, where `art` is `Art`.
        if !top.iter().any(|n| n.eq_ignore_ascii_case(dir)) {
            continue;
        }
        let path = drive.join(dir);
        match fs::metadata(&path) {
            Ok(m) if m.is_dir() => walk(&path, dir, &mut out)?,
            Ok(_) => {}
            // Listed in another case, on a drive where case counts: not this folder.
            Err(e) if e.kind() == io::ErrorKind::NotFound && !top.iter().any(|n| n == dir) => {}
            Err(e) => return Err(unreadable(&path, e)),
        }
    }
    out.sort();
    Ok(out)
}

fn walk(dir: &Path, rel: &str, out: &mut Vec<String>) -> io::Result<()> {
    for e in fs::read_dir(dir).map_err(|e| unreadable(dir, e))? {
        let e = e.map_err(|e| unreadable(dir, e))?;
        let name = e.file_name().to_string_lossy().into_owned();
        let t = e.file_type().map_err(|err| unreadable(&e.path(), err))?;
        if t.is_dir() {
            walk(&e.path(), &format!("{rel}/{name}"), out)?;
        } else if t.is_file() {
            out.push(format!("{rel}/{name}"));
        }
    }
    Ok(())
}

/// The same error, saying which file or folder it was.
fn unreadable(path: &Path, e: io::Error) -> io::Error {
    io::Error::new(e.kind(), format!("could not read {}: {e}", path.display()))
}

fn path_of(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part))
}

/// The copies in `data`, oldest first.
pub fn list(data: &Path) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(data.join(FOLDER))
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| !n.starts_with('.'))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// Does the copy at `dir` hold exactly `files` from `drive`, byte for byte?
fn same(drive: &Path, dir: &Path, files: &[String]) -> bool {
    files_on(dir).is_ok_and(|f| f == files)
        && files.iter().all(|rel| match (fs::read(path_of(drive, rel)), fs::read(path_of(dir, rel))) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        })
}

/// Is [`STATE`], changed or new, the one difference between `files` on `drive` and the copy at `dir`?
fn only_the_state_differs(drive: &Path, dir: &Path, files: &[String]) -> bool {
    let others = |f: &[String]| f.iter().filter(|r| *r != STATE).cloned().collect::<Vec<_>>();
    let rest = others(files);
    rest.len() < files.len()
        && files_on(dir).is_ok_and(|f| others(&f) == rest)
        && rest.iter().all(|rel| match (fs::read(path_of(drive, rel)), fs::read(path_of(dir, rel))) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        })
}

/// Does the copy called `name` hold the queue, the place in the song and the Shelf?
pub fn holds_state(data: &Path, name: &str) -> bool {
    data.join(FOLDER).join(name).join(STATE).is_file()
}

/// Copy `from` over `to` through a temporary name: a full drive or a pulled cable leaves `to` whole.
fn replace(from: &Path, to: &Path) -> io::Result<()> {
    let leaf = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = to.with_file_name(format!(".{leaf}.flint-partial"));
    let put = fs::copy(from, &tmp).and_then(|_| fs::rename(&tmp, to));
    if put.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    put.map(drop)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Taken {
    /// Nothing of the player's own on the drive.
    Nothing,
    /// The newest copy already holds this.
    Unchanged(String),
    /// Only [`STATE`] differed: it was refreshed inside the newest copy.
    Refreshed(String),
    New {
        name: String,
        files: usize,
        bytes: u64,
    },
}

/// Copy the player's own files on `drive` into `data/backups/<stamp>`, unless the newest copy
/// already holds them. Written to a hidden folder first and renamed, so a copy that is there is
/// whole. Keeps the newest [`KEEP`].
pub fn take(drive: &Path, data: &Path, stamp: &str) -> io::Result<Taken> {
    take_sparing(drive, data, stamp, None)
}

/// [`take`], never rotating out the copy called `spare`: the one a restore is reading.
fn take_sparing(drive: &Path, data: &Path, stamp: &str, spare: Option<&str>) -> io::Result<Taken> {
    let files = files_on(drive)?;
    if files.is_empty() {
        return Ok(Taken::Nothing);
    }
    let root = data.join(FOLDER);
    if let Some(newest) = list(data).pop() {
        let dir = root.join(&newest);
        if same(drive, &dir, &files) {
            return Ok(Taken::Unchanged(newest));
        }
        // A restore (`spare`) always gets a whole copy of its own, so it never writes into the copy
        // it is putting back.
        if spare.is_none() && !dir.join(UNDO).exists() && only_the_state_differs(drive, &dir, &files) {
            replace(&path_of(drive, STATE), &path_of(&dir, STATE))?;
            return Ok(Taken::Refreshed(newest));
        }
    }
    let tmp = root.join(format!(".{stamp}"));
    let _ = fs::remove_dir_all(&tmp);
    let mut bytes = 0;
    for rel in &files {
        let to = path_of(&tmp, rel);
        let from = path_of(drive, rel);
        let copied = fs::create_dir_all(to.parent().unwrap_or(&tmp))
            .and_then(|_| fs::copy(&from, &to).map_err(|e| unreadable(&from, e)));
        match copied {
            Ok(n) => bytes += n,
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp);
                return Err(e);
            }
        }
    }
    // Two copies in one second: the second gets a suffix rather than replacing the first.
    let mut name = stamp.to_string();
    let mut n = 1;
    while root.join(&name).exists() {
        n += 1;
        name = format!("{stamp} ({n})");
    }
    fs::rename(&tmp, root.join(&name))?;
    let all = list(data);
    for old in all[..all.len().saturating_sub(KEEP)].iter().filter(|old| Some(old.as_str()) != spare) {
        let _ = fs::remove_dir_all(root.join(old));
    }
    Ok(Taken::New { name, files: files.len(), bytes })
}

/// Put copy `name` back on `drive`: each of its files replaces the player's. Files the player has
/// that the copy does not are left alone. A copy of the player as it is is taken first (`stamp`),
/// and returned, so the restore can be undone with it. Every file of the copy is read through
/// before anything is written, so one that cannot be read stops the restore before it starts.
pub fn restore(data: &Path, name: &str, drive: &Path, stamp: &str) -> io::Result<(Taken, usize)> {
    let from = data.join(FOLDER).join(name);
    if name.starts_with('.') || !from.is_dir() {
        return Err(io::Error::new(io::ErrorKind::NotFound, format!("no backup called {name}")));
    }
    let files = files_on(&from)?;
    for rel in &files {
        let path = path_of(&from, rel);
        fs::File::open(&path).and_then(|mut f| io::copy(&mut f, &mut io::sink())).map_err(|e| unreadable(&path, e))?;
    }
    let before = take_sparing(drive, data, stamp, Some(name))?;
    if let Taken::New { name, .. } | Taken::Unchanged(name) = &before {
        fs::write(data.join(FOLDER).join(name).join(UNDO), [])?;
    }
    for rel in &files {
        let to = path_of(drive, rel);
        fs::create_dir_all(to.parent().unwrap_or(drive))?;
        replace(&path_of(&from, rel), &to)?;
    }
    Ok((before, files.len()))
}

/// A folder name for now, in local time: `2026-10-23 183005`. Sorts by time.
pub fn stamp_now() -> String {
    let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    let t = utc + crate::localtime::utc_offset_at(utc);
    let (y, m, d) = crate::localtime::civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02} {:02}{:02}{:02}", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);
    impl Dir {
        fn new(tag: &str) -> Dir {
            let p = std::env::temp_dir().join(format!("flint-backup-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Dir(p)
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn put(root: &Path, rel: &str, body: &str) {
        let p = path_of(root, rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }

    #[test]
    fn the_players_own_files_and_nothing_else() {
        let d = Dir::new("pick");
        for (rel, body) in [
            ("cinder_settings.conf", "theme=night"),
            ("cinder_liked.conf", "1"),
            ("cinder_stats.tsv", "x"),
            (".scrobbler.log", "#AUDIOSCROBBLER/1.1"),
            ("cinder_playlists/Night Bus.m3u8", "#EXTM3U"),
            ("cinder_palettes/mine.palette", "p"),
            ("cinder_themes/soft/theme.conf", "t"),
            ("cinder_radio.txt", "http://a.example/live"),
            ("glue5.conf", "e\t/a.flac\t/b.flac"),
            ("cinder_lastfm.txt", "sign-in"),
            ("cinder_listenbrainz.txt", "sign-in"),
            ("cinder_wifi.txt", "password"),
            ("Art/covers/a.jpg", "jpg"),
            ("cinderhome.log", "log"),
            ("cinder_discovery.txt", "probe"),
            ("cinder_screen.png", "png"),
            ("MUSIC/A/01.flac", "music"),
        ] {
            put(&d.0, rel, body);
        }
        assert_eq!(
            files_on(&d.0).unwrap(),
            [
                ".scrobbler.log",
                "Art/covers/a.jpg",
                "cinder_liked.conf",
                "cinder_palettes/mine.palette",
                "cinder_playlists/Night Bus.m3u8",
                "cinder_radio.txt",
                "cinder_settings.conf",
                "cinder_stats.tsv",
                "cinder_themes/soft/theme.conf",
                "glue5.conf"
            ]
        );
    }

    #[test]
    fn a_copy_is_taken_when_something_changed_and_restored_with_an_undo() {
        let player = Dir::new("player");
        let data = Dir::new("data");
        assert_eq!(take(&player.0, &data.0, "2026-10-23 100000").unwrap(), Taken::Nothing);
        put(&player.0, "cinder_liked.conf", "1\n2\n");
        put(&player.0, "cinder_playlists/Night Bus.m3u8", "#EXTM3U\n/contents/MUSIC/a.flac\n");
        let first = take(&player.0, &data.0, "2026-10-23 100001").unwrap();
        assert_eq!(
            first,
            Taken::New {
                name: "2026-10-23 100001".into(),
                files: 2,
                bytes: ("1\n2\n".len() + "#EXTM3U\n/contents/MUSIC/a.flac\n".len()) as u64
            }
        );
        assert_eq!(
            take(&player.0, &data.0, "2026-10-23 100002").unwrap(),
            Taken::Unchanged("2026-10-23 100001".into()),
            "the same files are not copied twice"
        );

        // The player is reset: the playlist is gone and the likes are different.
        fs::remove_dir_all(player.0.join("cinder_playlists")).unwrap();
        put(&player.0, "cinder_liked.conf", "9\n");
        put(&player.0, "cinder_settings.conf", "new=1\n");
        let (undo, n) = restore(&data.0, "2026-10-23 100001", &player.0, "2026-10-23 110000").unwrap();
        assert_eq!(n, 2);
        assert!(matches!(undo, Taken::New { ref name, files: 2, .. } if name == "2026-10-23 110000"), "{undo:?}");
        assert_eq!(fs::read_to_string(player.0.join("cinder_liked.conf")).unwrap(), "1\n2\n");
        assert!(player.0.join("cinder_playlists/Night Bus.m3u8").is_file());
        assert_eq!(fs::read_to_string(player.0.join("cinder_settings.conf")).unwrap(), "new=1\n", "left alone");
        assert_eq!(list(&data.0), ["2026-10-23 100001", "2026-10-23 110000"]);
        assert!(restore(&data.0, "nope", &player.0, "x").is_err());
    }

    #[test]
    fn stations_themes_and_songs_kept_together_come_back() {
        let player = Dir::new("own-player");
        let data = Dir::new("own-data");
        let own = ["cinder_radio.txt", "cinder_themes/soft/theme.conf", "glue5.conf"];
        for rel in own {
            put(&player.0, rel, "mine");
        }
        take(&player.0, &data.0, "2026-12-24 100000").unwrap();
        put(&player.0, "cinder_radio.txt", "changed");
        fs::remove_file(player.0.join("glue5.conf")).unwrap();
        fs::remove_dir_all(player.0.join("cinder_themes")).unwrap();
        let (_, n) = restore(&data.0, "2026-12-24 100000", &player.0, "2026-12-24 110000").unwrap();
        assert_eq!(n, 3);
        for rel in own {
            assert_eq!(fs::read_to_string(path_of(&player.0, rel)).unwrap(), "mine", "{rel}");
        }
    }

    #[test]
    fn only_the_newest_are_kept() {
        let player = Dir::new("keep-player");
        let data = Dir::new("keep-data");
        for i in 0..KEEP + 3 {
            put(&player.0, "cinder_liked.conf", &i.to_string());
            take(&player.0, &data.0, &format!("2026-10-23 1{i:05}")).unwrap();
        }
        let kept = list(&data.0);
        assert_eq!(kept.len(), KEEP);
        assert_eq!(kept[0], "2026-10-23 100003", "the three oldest went");
    }

    #[test]
    fn the_stamp_sorts_by_time() {
        let s = stamp_now();
        assert_eq!(s.len(), "2026-10-23 183005".len());
        assert_eq!(&s[4..5], "-");
    }

    /// Restoring takes a copy first, which rotated the oldest copy out: the very one being put back.
    #[test]
    fn restoring_the_oldest_copy_of_a_full_shelf_still_restores_it() {
        let player = Dir::new("oldest-player");
        let data = Dir::new("oldest-data");
        for i in 0..KEEP {
            put(&player.0, "cinder_liked.conf", &i.to_string());
            take(&player.0, &data.0, &format!("2026-10-23 1{i:05}")).unwrap();
        }
        put(&player.0, "cinder_liked.conf", "changed since");
        let (_, n) = restore(&data.0, "2026-10-23 100000", &player.0, "2026-10-24 100000").unwrap();
        assert_eq!(n, 1);
        assert_eq!(fs::read_to_string(player.0.join("cinder_liked.conf")).unwrap(), "0");
    }

    /// Written in place, a pulled cable or a full drive leaves half a file where the player's was.
    /// A second name for the player's file shows whether it was written into or replaced.
    #[test]
    fn a_restore_replaces_a_file_and_never_writes_into_it() {
        let player = Dir::new("atomic-player");
        let data = Dir::new("atomic-data");
        put(&player.0, "cinder_liked.conf", "from the backup");
        take(&player.0, &data.0, "2026-10-23 100000").unwrap();
        put(&player.0, "cinder_liked.conf", "on the player now");
        let witness = player.0.join("witness");
        fs::hard_link(player.0.join("cinder_liked.conf"), &witness).unwrap();
        restore(&data.0, "2026-10-23 100000", &player.0, "2026-10-23 110000").unwrap();
        assert_eq!(fs::read_to_string(&witness).unwrap(), "on the player now");
        assert_eq!(fs::read_to_string(player.0.join("cinder_liked.conf")).unwrap(), "from the backup");
    }

    fn read(root: &Path, rel: &str) -> String {
        fs::read_to_string(path_of(root, rel)).unwrap()
    }

    /// A player with a like and, when `state` is given, a queue; and somewhere to copy them.
    fn with_state(tag: &str, state: Option<&str>) -> (Dir, Dir) {
        let player = Dir::new(&format!("{tag}-player"));
        put(&player.0, "cinder_liked.conf", "1");
        if let Some(s) = state {
            put(&player.0, STATE, s);
        }
        (player, Dir::new(&format!("{tag}-data")))
    }

    #[test]
    fn a_new_place_in_the_queue_refreshes_the_newest_copy() {
        let (player, data) = with_state("moved", Some("at 0:10"));
        take(&player.0, &data.0, "2026-12-25 100000").unwrap();
        put(&player.0, STATE, "at 0:20");
        assert_eq!(
            take(&player.0, &data.0, "2026-12-25 100001").unwrap(),
            Taken::Refreshed("2026-12-25 100000".into())
        );
        assert_eq!(list(&data.0), ["2026-12-25 100000"], "no new copy, so none is rotated out");
        let copy = data.0.join(FOLDER).join("2026-12-25 100000");
        assert_eq!(read(&copy, STATE), "at 0:20");
        assert_eq!(files_on(&copy).unwrap(), ["cinder_liked.conf", STATE], "no part file is left");
        assert!(holds_state(&data.0, "2026-12-25 100000"));
        assert_eq!(take(&player.0, &data.0, "x").unwrap(), Taken::Unchanged("2026-12-25 100000".into()));
    }

    /// Written through a temporary name: the copy's file is replaced, not written into.
    #[test]
    fn the_state_is_replaced_in_the_copy_and_never_written_into_it() {
        let (player, data) = with_state("state-atomic", Some("old"));
        take(&player.0, &data.0, "2026-12-25 100000").unwrap();
        let witness = data.0.join("witness");
        fs::hard_link(data.0.join(FOLDER).join("2026-12-25 100000").join(STATE), &witness).unwrap();
        put(&player.0, STATE, "new");
        take(&player.0, &data.0, "2026-12-25 100001").unwrap();
        assert_eq!(fs::read_to_string(&witness).unwrap(), "old");
    }

    #[test]
    fn a_copy_from_before_there_was_a_state_gains_it() {
        let (player, data) = with_state("gains", None);
        take(&player.0, &data.0, "2026-12-25 100000").unwrap();
        assert!(!holds_state(&data.0, "2026-12-25 100000"));
        put(&player.0, STATE, "queue");
        assert_eq!(
            take(&player.0, &data.0, "2026-12-25 100001").unwrap(),
            Taken::Refreshed("2026-12-25 100000".into())
        );
        assert_eq!(list(&data.0), ["2026-12-25 100000"]);
        assert!(holds_state(&data.0, "2026-12-25 100000"));
    }

    #[test]
    fn anything_else_changing_with_the_state_makes_a_new_copy() {
        let (player, data) = with_state("both", Some("old"));
        take(&player.0, &data.0, "2026-12-25 100000").unwrap();
        put(&player.0, STATE, "new");
        put(&player.0, "cinder_liked.conf", "2");
        assert!(matches!(take(&player.0, &data.0, "2026-12-25 100001").unwrap(), Taken::New { .. }));
        // A file added or taken away is a difference too, the state's own removal included.
        put(&player.0, "cinder_stats.tsv", "s");
        put(&player.0, STATE, "newer");
        assert!(matches!(take(&player.0, &data.0, "2026-12-25 100002").unwrap(), Taken::New { .. }));
        fs::remove_file(player.0.join(STATE)).unwrap();
        assert!(matches!(take(&player.0, &data.0, "2026-12-25 100003").unwrap(), Taken::New { .. }));
        assert_eq!(read(&data.0.join(FOLDER).join("2026-12-25 100002"), STATE), "newer", "the old one is kept");
        assert_eq!(read(&data.0.join(FOLDER).join("2026-12-25 100000"), STATE), "old");
    }

    /// Restoring the newest copy when only the state has moved on: the copy taken first must not be
    /// merged into the copy being put back, nor anything merged into that one afterwards.
    #[test]
    fn a_restore_never_merges_the_state_into_the_copy_it_puts_back_or_the_one_that_undoes_it() {
        let (player, data) = with_state("restore-state", Some("at the start"));
        take(&player.0, &data.0, "2026-12-25 100000").unwrap();
        put(&player.0, STATE, "much later");
        let (undo, _) = restore(&data.0, "2026-12-25 100000", &player.0, "2026-12-25 110000").unwrap();
        assert!(matches!(undo, Taken::New { ref name, files: 2, .. } if name == "2026-12-25 110000"), "{undo:?}");
        assert_eq!(read(&player.0, STATE), "at the start");
        assert_eq!(read(&data.0.join(FOLDER).join("2026-12-25 100000"), STATE), "at the start");
        // The next read sees the restored state: the undo copy keeps what it was taken with.
        assert!(matches!(take(&player.0, &data.0, "2026-12-25 110001").unwrap(), Taken::New { .. }));
        assert_eq!(read(&data.0.join(FOLDER).join("2026-12-25 110000"), STATE), "much later");
    }

    /// The same when the copy taken first is one already there, unchanged.
    #[test]
    fn an_unchanged_copy_that_undoes_a_restore_is_left_alone_too() {
        let (player, data) = with_state("restore-same", Some("first"));
        take(&player.0, &data.0, "2026-12-25 100000").unwrap();
        put(&player.0, "cinder_liked.conf", "2");
        take(&player.0, &data.0, "2026-12-25 100001").unwrap();
        let (undo, _) = restore(&data.0, "2026-12-25 100000", &player.0, "2026-12-25 110000").unwrap();
        assert_eq!(undo, Taken::Unchanged("2026-12-25 100001".into()));
        put(&player.0, "cinder_liked.conf", "2");
        put(&player.0, STATE, "after the restore");
        assert!(matches!(take(&player.0, &data.0, "2026-12-25 110001").unwrap(), Taken::New { .. }));
        assert_eq!(read(&data.0.join(FOLDER).join("2026-12-25 100001"), STATE), "first");
    }

    #[test]
    fn a_missing_drive_is_an_error_and_a_missing_folder_is_not() {
        let player = Dir::new("absent");
        assert!(files_on(&player.0.join("gone")).is_err());
        put(&player.0, "cinder_liked.conf", "1");
        assert_eq!(files_on(&player.0).unwrap(), ["cinder_liked.conf"]);
    }

    /// Permissions stand in for a failing drive. Root reads everything, so there is nothing to see.
    #[cfg(unix)]
    fn lock(path: &Path) -> bool {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        let locked = if path.is_dir() { fs::read_dir(path).is_err() } else { fs::read(path).is_err() };
        if !locked {
            unlock(path);
        }
        locked
    }

    #[cfg(unix)]
    fn unlock(path: &Path) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_player_that_cannot_be_read_whole_makes_no_copy_and_takes_no_restore() {
        for rel in ["cinder_playlists", "cinder_playlists/sub", "cinder_liked.conf"] {
            let (player, data) = with_state("unreadable", Some("old"));
            put(&player.0, "cinder_playlists/sub/a.m3u8", "#EXTM3U");
            take(&player.0, &data.0, "2026-12-25 100000").unwrap();
            put(&player.0, STATE, "new");
            let path = path_of(&player.0, rel);
            if !lock(&path) {
                return;
            }
            let taken = take(&player.0, &data.0, "2026-12-25 100001");
            let restored = restore(&data.0, "2026-12-25 100000", &player.0, "2026-12-25 100002");
            unlock(&path);
            assert!(taken.is_err(), "{rel}: {taken:?}");
            assert!(restored.is_err(), "{rel}: {restored:?}");
            assert_eq!(read(&player.0, STATE), "new", "{rel}: nothing was written to the player");
            assert_eq!(list(&data.0), ["2026-12-25 100000"], "{rel}");
            assert_eq!(read(&data.0.join(FOLDER).join("2026-12-25 100000"), STATE), "old", "{rel}");
            assert_eq!(fs::read_dir(data.0.join(FOLDER)).unwrap().count(), 1, "{rel}: no part copy left");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_that_cannot_be_read_whole_is_not_put_back() {
        let (player, data) = with_state("bad-copy", Some("old"));
        take(&player.0, &data.0, "2026-12-25 100000").unwrap();
        put(&player.0, STATE, "new");
        let path = data.0.join(FOLDER).join("2026-12-25 100000").join(STATE);
        if !lock(&path) {
            return;
        }
        let restored = restore(&data.0, "2026-12-25 100000", &player.0, "2026-12-25 110000");
        unlock(&path);
        assert!(restored.is_err());
        assert_eq!(read(&player.0, "cinder_liked.conf"), "1");
        assert_eq!(read(&player.0, STATE), "new");
        assert_eq!(list(&data.0), ["2026-12-25 100000"]);
    }
}
