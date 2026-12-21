//! Experimental, opt-in PC analysis. Share the library walker and audio identity
//! with sync. The optional encoder has no role in ordinary scans or transfers.
use flint_core::{cache, library};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const WORKER: &str = include_str!("../../../tools/moods.py");

fn recordings(paths: &[PathBuf]) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut tracks = BTreeMap::new();
    for path in paths {
        if std::env::var_os("FLINT_MOOD_STOP").is_some_and(|p| Path::new(&p).exists()) {
            return Err("Cancelled".into());
        }
        if !path.is_file() || !path.to_str().is_some_and(|s| !s.contains(['\r', '\n'])) {
            return Err(format!("expected a readable single-line UTF-8 file path: {}", path.display()));
        }
        let key = cache::content_key(path)
            .map_err(|e| format!("{}: {e}", path.display()))?
            .ok_or_else(|| format!("unrecognised audio: {}", path.display()))?;
        tracks.entry(key).or_insert_with(|| path.clone());
    }
    if tracks.is_empty() || tracks.len() > 32768 {
        return Err("the pilot needs 1–32768 distinct FLAC or MP3 recordings".into());
    }
    Ok(tracks)
}

fn paths_from_file(list: &Path) -> Result<Vec<PathBuf>, String> {
    let base = list.parent().unwrap_or(Path::new("."));
    let body = std::fs::read_to_string(list).map_err(|e| format!("{}: {e}", list.display()))?;
    Ok(body.lines().filter(|s| !s.is_empty()).map(|line| base.join(line)).collect())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let mut args = args.iter().map(String::as_str);
    let paths = match args.next() {
        Some("--list") => paths_from_file(Path::new(args.next().ok_or("missing list file")?))?,
        Some(dir) if !dir.starts_with('-') => library::walk(Path::new(dir)).map_err(|e| format!("{dir}: {e}"))?,
        _ => return Err(super::USAGE.into()),
    };
    let mut python = if cfg!(windows) { "python" } else { "python3" };
    let mut cache_dir = cache::default_dir();
    let mut worker = Vec::new();
    while let Some(flag) = args.next() {
        match flag {
            "--python" => python = args.next().ok_or("missing Python executable")?,
            "--cache" => cache_dir = args.next().ok_or("missing cache folder")?.into(),
            "--rebuild" => worker.push(flag),
            "--model" | "--presets" | "--out" | "--jobs" => {
                worker.push(flag);
                worker.push(args.next().ok_or_else(|| format!("missing value for {flag}"))?);
            }
            _ => return Err(format!("unknown moods option: {flag}")),
        }
    }
    let tracks = recordings(&paths)?;
    eprintln!("{} files, {} distinct recordings", paths.len(), tracks.len());
    // One long-lived process for the model. Require an explicit trailer so an
    // interrupted pipe cannot cause a partial library to replace the last index.
    let mut child = Command::new(python)
        .args(["-B", "-c", WORKER, "--cache"])
        .arg(cache_dir.join("moods"))
        .args(worker)
        .env("PYTHONUTF8", "1")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start {python}: {e}"))?;
    let send = || -> std::io::Result<()> {
        let mut pipe = child.stdin.take().expect("piped stdin");
        for (key, path) in tracks {
            writeln!(pipe, "{key}\t{}", path.display())?;
        }
        writeln!(pipe, "END")
    }();
    let result = child.wait().map_err(|e| e.to_string())?;
    if !result.success() {
        return Err(format!("mood analysis stopped ({result})"));
    }
    send.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_identity_survives_a_retag_and_a_move() {
        let root = std::env::temp_dir().join(format!("flint-moods-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let audio = [0xff, 0xfb, 0x90, 0x44].repeat(256);
        let a = root.join("a.mp3");
        let b = root.join("another name.mp3");
        std::fs::write(&a, &audio).unwrap();
        let id3 = b"ID3\x03\0\0\0\0\0\0";
        std::fs::write(&b, [id3.as_slice(), &audio].concat()).unwrap();
        let list = root.join("list.txt");
        std::fs::write(&list, "a.mp3\r\nanother name.mp3\r\n").unwrap();
        let paths = paths_from_file(&list).unwrap();
        assert_eq!(recordings(&paths).unwrap().len(), 1);
        std::fs::write(&b, [&audio[..], &[3, 4]].concat()).unwrap();
        assert_eq!(recordings(&paths).unwrap().len(), 2);
        std::fs::remove_file(&a).unwrap();
        assert!(recordings(&paths).is_err());
        assert!(recordings(&[]).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
