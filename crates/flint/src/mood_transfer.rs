//! `flint moods preview` and `send`: match actual audio on mounted volumes, in-process.
use flint_core::{cache, library, sync};
use flint_moods::transfer::{self, Action, Found};
use std::path::{Path, PathBuf};

fn scan(out: &mut Vec<Found>, root: &Path, volume: u8) -> Result<(), String> {
    let files = library::walk(root).map_err(|e| format!("{}: {e}", root.display()))?;
    for (i, path) in files.iter().enumerate() {
        flint_moods::cancelled(flint_moods::stop_file().as_deref())?;
        let rel = path.strip_prefix(root).ok().and_then(Path::to_str).ok_or("invalid path")?.replace('\\', "/");
        if rel.contains(['\r', '\n', '\t']) {
            return Err("invalid path".into());
        }
        let before = cache::stat(path).map_err(|e| e.to_string())?;
        let key = cache::content_key(path)
            .map_err(|e| format!("{rel}: {e}"))?
            .ok_or_else(|| format!("{rel}: unsupported audio"))?;
        if cache::stat(path).map_err(|e| e.to_string())? != before {
            return Err(format!("{rel} changed during the scan"));
        }
        out.push(Found { volume, size: before.0, key, name: rel });
        if (i + 1) % 250 == 0 {
            eprintln!("{} / {} checked", i + 1, files.len())
        }
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let cmd = args[0].as_str();
    let index = Path::new(args.get(1).ok_or("missing index")?);
    let mut roots = Vec::<PathBuf>::new();
    let (mut internal, mut sd, mut seed) = (None, None, None);
    let (mut apply, mut explore) = (false, false);
    let mut it = args[2..].iter().map(String::as_str);
    if cmd == "preview" {
        roots.push(it.next().ok_or("missing library")?.into())
    }
    while let Some(flag) = it.next() {
        if flag == "--explore" && cmd == "preview" {
            explore = true;
            continue;
        }
        if flag == "--apply" && cmd == "send" {
            apply = true;
            continue;
        }
        let val = it.next().ok_or("missing argument")?;
        match flag {
            "--internal" | "--sd" if cmd == "send" => {
                if roots.len() != usize::from(flag == "--sd") {
                    return Err("give internal storage first, then the optional card".into());
                }
                let root = Path::new(val);
                let music = sync::sync_root(root);
                if music == root || music.is_symlink() {
                    return Err("select the drive containing MUSIC".into());
                }
                roots.push(music);
                *(if flag == "--sd" { &mut sd } else { &mut internal }) = Some(root);
            }
            "--seed" if cmd == "preview" => seed = Some(val),
            _ => return Err(format!("unexpected option {flag}")),
        }
    }
    if roots.is_empty() {
        return Err("missing --internal drive".into());
    }
    if roots.len() == 2 && roots[0].canonicalize().ok() == roots[1].canonicalize().ok() {
        return Err("choose two different drives".into());
    }
    let action = match internal {
        Some(internal) => Action::Send { internal, sd, apply },
        None if explore => Action::Explore { library: &roots[0] },
        None => Action::Preview { seed },
    };
    let pairs = cache::default_dir().join("moods/conversions.tsv");
    let found = || {
        let mut found = Vec::new();
        for (volume, root) in (0..).zip(&roots) {
            scan(&mut found, root, volume)?;
        }
        Ok(found)
    };
    transfer::run(index, &pairs, action, found, flint_moods::stop_file().as_deref())
}
