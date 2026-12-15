//! Shared Cinder themes: a list on the web, a folder each on the player.
//!
//! A theme is a folder `<id>/` of `theme.conf` and, now and then, a picture or a font of its own.
//! The player keeps them in `cinder_themes/<id>/` at the root of its internal storage and refuses a
//! theme whose keys it does not like — so Flint checks only what decides whether it is SAFE to write
//! (the id, the file names, the sizes) and leaves the theme's keys to the site and the player.
//! Shared palettes (`palette.rs`) are the model: the same `Have` states, the same rule that a folder
//! you already have is never replaced.

use crate::http::{get_bytes, get_form};
use crate::palette::{Have, SHARED_MAX};
use std::fs;
use std::path::Path;

/// The folder on the player's internal storage.
pub const DIR_NAME: &str = "cinder_themes";
pub const SITE: &str = "https://superwilso.github.io/cinder-themes/";
/// Where the editor lives when this build does not carry it.
pub const MAKE_URL: &str = "https://superwilso.github.io/cinder-themes/make/";
pub const SHARED_INDEX: &str = "https://raw.githubusercontent.com/superwilso/cinder-themes/main/themes/index.txt";
/// A theme's file is this plus `<id>/<file>`.
pub const SHARED_RAW: &str = "https://raw.githubusercontent.com/superwilso/cinder-themes/main/themes/";
/// Cinder's own themes: the player refuses these ids.
pub const BUILTIN: [&str; 7] = ["cinder", "big-art", "ledger", "paper-soft", "nocturne", "terminal", "clock"];
pub const CONF: &str = "theme.conf";
pub const MAX_CONF: usize = 16 * 1024;
pub const MAX_TOTAL: usize = 2 * 1024 * 1024;
const EXTENSIONS: [&str; 4] = ["conf", "png", "ttf", "otf"];

/// One theme in the shared list.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct SharedTheme {
    pub id: String,
    pub files: Vec<String>,
    /// The `name =` line of its `theme.conf`; the id when it has none.
    pub name: String,
    /// On the player: nothing of that id, the same theme, or someone's own.
    pub have: Have,
}

/// What an install did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Written now, or already there byte for byte.
    Installed,
    /// A different folder of that id is there: left alone.
    Different,
}

fn valid_id(id: &str) -> bool {
    let b = id.as_bytes();
    (1..=32).contains(&b.len())
        && (b[0].is_ascii_lowercase() || b[0].is_ascii_digit())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-' || *c == b'_')
}

fn plain(file: &str) -> bool {
    !file.is_empty()
        && file.len() <= 64
        && !file.starts_with('.')
        && !file.contains("..")
        && file.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        && file.rsplit_once('.').is_some_and(|(_, e)| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Is `id` with `files` something Flint may write? The reason when not.
pub fn check(id: &str, files: &[String]) -> Result<(), String> {
    if !valid_id(id) {
        return Err(format!("`{id}` is not a theme id: lowercase letters, digits, - and _, at most 32"));
    }
    if BUILTIN.contains(&id) {
        return Err(format!("`{id}` is one of Cinder's own themes"));
    }
    if files.first().map(String::as_str) != Some(CONF) {
        return Err(format!("{id}: {CONF} must come first"));
    }
    for (i, f) in files.iter().enumerate() {
        if !plain(f) {
            return Err(format!("{id}: `{f}` is not a plain file name of a kind a theme may hold"));
        }
        if files[..i].contains(f) {
            return Err(format!("{id}: `{f}` is listed twice"));
        }
    }
    Ok(())
}

/// The themes in the shared list that pass [`check`], in order. A bad line is left out, so it can
/// never become a path outside the folder.
pub fn parse_index(body: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = Vec::new();
    for line in body.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let mut words = line.split(' ');
        let id = words.next().unwrap_or("").to_string();
        let files: Vec<String> = words.map(str::to_string).collect();
        if check(&id, &files).is_ok() && !out.iter().any(|(i, _)| *i == id) {
            out.push((id, files));
        }
        if out.len() == SHARED_MAX {
            break;
        }
    }
    out
}

/// The name a `theme.conf` gives itself.
pub fn name_of(conf: &str) -> Option<String> {
    conf.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == "name" && !v.trim().is_empty()).then(|| v.trim().to_string())
    })
}

/// A folder's files, as `(name, bytes)` sorted by name.
fn read_dir_files(dir: &Path) -> Option<Vec<(String, Vec<u8>)>> {
    let mut out: Vec<(String, Vec<u8>)> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| Some((e.file_name().to_string_lossy().into_owned(), fs::read(e.path()).ok()?)))
        .collect::<Option<_>>()?;
    out.sort();
    Some(out)
}

/// The shared list, ids and file names only.
pub fn read_index() -> Result<Vec<(String, Vec<String>)>, String> {
    let index = get_form(SHARED_INDEX, &[]).map_err(|e| format!("could not reach the shared themes: {e}"))?;
    if index.status != 200 {
        return Err(format!("the shared themes answered {}", index.status));
    }
    Ok(parse_index(&index.body))
}

/// The shared list, each theme's name read from its `theme.conf`, and where `root` (the player's
/// `cinder_themes`) already has it. Writes nothing. `step(done, of)` returns false to stop.
///
/// ponytail: `have` is judged by the folder's file names and its `theme.conf` only; the pictures
/// are not downloaded for a list. [`install`] compares every byte.
pub fn read_shared(
    root: Option<&Path>,
    step: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<Vec<SharedTheme>, String> {
    let list = read_index()?;
    let mut out = Vec::new();
    for (i, (id, files)) in list.iter().enumerate() {
        if !step(i, list.len()) {
            break;
        }
        let Ok(r) = get_form(&format!("{SHARED_RAW}{id}/{CONF}"), &[]) else { continue };
        if r.status != 200 || r.body.len() > MAX_CONF {
            continue;
        }
        let have = match root.map(|r| r.join(id)).filter(|d| d.is_dir()) {
            None => Have::Absent,
            Some(d) => {
                let mut names: Vec<&str> = files.iter().map(String::as_str).collect();
                names.sort();
                match read_dir_files(&d) {
                    Some(f)
                        if f.iter().map(|(n, _)| n.as_str()).eq(names.iter().copied())
                            && f.iter().any(|(n, b)| n == CONF && b == r.body.as_bytes()) =>
                    {
                        Have::Same
                    }
                    _ => Have::Different,
                }
            }
        };
        out.push(SharedTheme {
            id: id.clone(),
            files: files.clone(),
            name: name_of(&r.body).unwrap_or(id.clone()),
            have,
        });
    }
    Ok(out)
}

/// Put shared theme `id` in `root/<id>/`, fetching each file with `fetch`.
///
/// Everything is downloaded and checked in memory first, then written into a temporary folder
/// beside the destination and renamed into place: a download that fails, or a copy that dies half
/// way, leaves no folder of that id. A folder already there is never touched.
pub fn install(
    root: &Path,
    id: &str,
    files: &[String],
    fetch: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
) -> Result<Outcome, String> {
    check(id, files)?;
    let mut got: Vec<(String, Vec<u8>)> = Vec::new();
    let mut total = 0;
    for f in files {
        let bytes = fetch(f).map_err(|e| format!("{id}/{f}: {e}"))?;
        total += bytes.len();
        if total > MAX_TOTAL {
            return Err(format!("{id} is larger than {} MB", MAX_TOTAL >> 20));
        }
        if f == CONF && (bytes.len() > MAX_CONF || std::str::from_utf8(&bytes).is_err()) {
            return Err(format!("{id}/{CONF} must be UTF-8 text of at most {} KB", MAX_CONF >> 10));
        }
        got.push((f.clone(), bytes));
    }
    got.sort();
    let dest = root.join(id);
    if dest.exists() {
        return Ok(if read_dir_files(&dest).as_ref() == Some(&got) { Outcome::Installed } else { Outcome::Different });
    }
    let tmp = root.join(format!(".{id}.part"));
    let write = || -> std::io::Result<()> {
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)?;
        for (f, b) in &got {
            fs::write(tmp.join(f), b)?;
        }
        fs::rename(&tmp, &dest)
    };
    write().map_err(|e| {
        let _ = fs::remove_dir_all(&tmp);
        format!("{}: {e}", dest.display())
    })?;
    Ok(Outcome::Installed)
}

/// [`install`], downloading from the shared repository.
pub fn install_shared(root: &Path, id: &str, files: &[String]) -> Result<Outcome, String> {
    install(root, id, files, &mut |f| match get_bytes(&format!("{SHARED_RAW}{id}/{f}")) {
        Ok((200, b)) => Ok(b),
        Ok((s, _)) => Err(format!("the server answered {s}")),
        Err(e) => Err(e.to_string()),
    })
}

/// The sentence a finished install gets.
pub fn say(id: &str, o: Outcome) -> String {
    match o {
        Outcome::Installed => format!("Installed {id}: pick it on the player in Settings"),
        Outcome::Different => format!("You have a different {id}; rename or remove it to install this one"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("flint-theme-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }
    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn fetcher(f: &str) -> Result<Vec<u8>, String> {
        Ok(format!("name = Moss\n# {f}\n").into_bytes())
    }

    #[test]
    fn the_index_keeps_only_themes_that_are_safe_to_write() {
        let body = "# themes\n\nmoss theme.conf bg.png font.ttf\n\
                    Bad theme.conf\n\
                    cinder theme.conf\n\
                    nocturne theme.conf\n\
                    _x theme.conf\n\
                    nofiles\n\
                    first bg.png theme.conf\n\
                    up theme.conf ../x.png\n\
                    slash theme.conf a/b.png\n\
                    back theme.conf a\\b.png\n\
                    dot theme.conf .hidden.png\n\
                    ext theme.conf run.exe\n\
                    long theme.conf aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.png\n\
                    twice theme.conf a.png a.png\n\
                    paper theme.conf  a.png\n\
                    moss theme.conf\n\
                    ok-2_x theme.conf\n";
        let got = parse_index(body);
        let ids: Vec<&str> = got.iter().map(|(i, _)| i.as_str()).collect();
        assert_eq!(ids, ["moss", "ok-2_x"], "{got:?}");
        assert_eq!(got[0].1, ["theme.conf", "bg.png", "font.ttf"]);
        assert!(parse_index("# only a comment\n").is_empty());
        assert!(parse_index("").is_empty());
        assert!(valid_id(&"a".repeat(32)) && !valid_id(&"a".repeat(33)));
    }

    #[test]
    fn the_name_comes_from_the_name_line() {
        assert_eq!(name_of("# x\nname = Moss Light \nbg = #000000\n").as_deref(), Some("Moss Light"));
        assert_eq!(name_of("bg = #000000\n"), None);
    }

    #[test]
    fn install_writes_a_folder_and_a_second_install_is_the_same() {
        let root = tmp("install");
        let files = names(&["theme.conf", "bg.png"]);
        assert_eq!(install(&root, "moss", &files, &mut |f| fetcher(f)).unwrap(), Outcome::Installed);
        assert_eq!(fs::read(root.join("moss/bg.png")).unwrap(), fetcher("bg.png").unwrap());
        assert!(fs::read_to_string(root.join("moss/theme.conf")).unwrap().contains("Moss"));
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1, "no temporary folder left");
        assert_eq!(install(&root, "moss", &files, &mut |f| fetcher(f)).unwrap(), Outcome::Installed);
    }

    #[test]
    fn a_different_folder_of_that_id_is_left_alone() {
        let root = tmp("different");
        fs::create_dir_all(root.join("moss")).unwrap();
        fs::write(root.join("moss/theme.conf"), "name = Mine\n").unwrap();
        let files = names(&["theme.conf"]);
        let o = install(&root, "moss", &files, &mut |f| fetcher(f)).unwrap();
        assert_eq!(o, Outcome::Different);
        assert!(say("moss", o).contains("You have a different moss"));
        assert_eq!(fs::read_to_string(root.join("moss/theme.conf")).unwrap(), "name = Mine\n");
        // An extra file of theirs is different too.
        fs::write(root.join("moss/theme.conf"), fetcher("theme.conf").unwrap()).unwrap();
        fs::write(root.join("moss/mine.png"), "x").unwrap();
        assert_eq!(install(&root, "moss", &files, &mut |f| fetcher(f)).unwrap(), Outcome::Different);
    }

    #[test]
    fn a_download_that_fails_half_way_leaves_nothing() {
        let root = tmp("half");
        let files = names(&["theme.conf", "bg.png"]);
        let mut n = 0;
        let err = install(&root, "moss", &files, &mut |f| {
            n += 1;
            if n == 2 {
                Err("the connection dropped".into())
            } else {
                fetcher(f)
            }
        })
        .unwrap_err();
        assert!(err.contains("bg.png") && err.contains("dropped"), "{err}");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }

    #[test]
    fn a_theme_too_large_or_not_text_is_refused_before_anything_is_written() {
        let root = tmp("large");
        let files = names(&["theme.conf", "bg.png"]);
        let big = |f: &str| Ok(vec![b'a'; if f == "bg.png" { MAX_TOTAL } else { 10 }]);
        assert!(install(&root, "moss", &files, &mut |f| big(f)).unwrap_err().contains("larger than 2 MB"));
        let conf = names(&["theme.conf"]);
        assert!(install(&root, "moss", &conf, &mut |_| Ok(vec![b'a'; MAX_CONF + 1])).is_err());
        assert!(install(&root, "moss", &conf, &mut |_| Ok(vec![0xff, 0xfe])).is_err());
        assert!(install(&root, "nocturne", &conf, &mut |f| fetcher(f)).is_err());
        assert!(install(&root, "moss", &names(&["a.png"]), &mut |f| fetcher(f)).is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }
}
