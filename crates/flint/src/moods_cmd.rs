//! `flint moods <folder>` and `flint moods setup`. Share the library walker and audio identity
//! with sync. The model has no role in ordinary scans or transfers.
use flint_core::{cache, engine, library};
use flint_moods::analyse::{analyse, Options};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn recordings(paths: &[PathBuf]) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut tracks = BTreeMap::new();
    for path in paths {
        flint_moods::cancelled(flint_moods::stop_file().as_deref())?;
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

/// The one command that downloads anything.
pub fn setup(cache_dir: &Path) -> Result<(), String> {
    flint_moods::setup::set_up(&cache_dir.join("moods"), flint_moods::stop_file().as_deref())?;
    if let Err(why) = engine::locate_ffmpeg() {
        println!("Analyse also needs FFmpeg. {why}\nGet FFmpeg: {}", engine::FFMPEG_URL);
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let mut args = args.iter().map(String::as_str);
    let paths = match args.next() {
        Some("setup") => {
            return match (args.next(), args.next(), args.next()) {
                (None, _, _) => setup(&cache::default_dir()),
                (Some("--cache"), Some(dir), None) => setup(Path::new(dir)),
                _ => Err(super::USAGE.into()),
            }
        }
        Some("--list") => paths_from_file(Path::new(args.next().ok_or("missing list file")?))?,
        Some(dir) if !dir.starts_with('-') => library::walk(Path::new(dir)).map_err(|e| format!("{dir}: {e}"))?,
        _ => return Err(super::USAGE.into()),
    };
    let mut cache_dir = cache::default_dir();
    let (mut model, mut out) = (None, None);
    let (mut jobs, mut rebuild) = (2, false);
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("missing value for {flag}"));
        match flag {
            "--cache" => cache_dir = value()?.into(),
            "--model" => model = Some(PathBuf::from(value()?)),
            "--out" => out = Some(PathBuf::from(value()?)),
            "--jobs" => jobs = value()?.parse().map_err(|_| "--jobs needs a number")?,
            "--rebuild" => rebuild = true,
            _ => return Err(format!("unknown moods option: {flag}")),
        }
    }
    let out = out.ok_or("missing --out file.mood")?;
    let home = cache_dir.join("moods");
    // Before the library is read: with no model there is nothing to wait for.
    let model = flint_moods::engine::load(&home, model.as_deref())?;
    let tracks = recordings(&paths)?;
    let (files, distinct) = (paths.len(), tracks.len());
    eprintln!(
        "{files} file{}, {distinct} distinct recording{}",
        flint_core::plural(files),
        flint_core::plural(distinct)
    );
    let files: Vec<_> = tracks.into_iter().collect();
    let stop = flint_moods::stop_file();
    let options = Options { cache: &home, out: &out, jobs, rebuild, stop: stop.as_deref() };
    analyse(&options, &files, &*model)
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

    #[test]
    fn analyse_without_a_model_says_set_up_and_python_is_gone() {
        let root = std::env::temp_dir().join(format!("flint-moods-cmd-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let go = |args: &[&str]| {
            let mut all = vec![root.display().to_string(), "--cache".into(), root.display().to_string()];
            all.extend(args.iter().map(|s| s.to_string()));
            run(&all).unwrap_err()
        };
        let why = go(&["--out", "x.mood"]);
        assert!(why.starts_with("Set up Moods first"), "{why}");
        for gone in ["--python", "--presets"] {
            assert_eq!(go(&[gone, "x"]), format!("unknown moods option: {gone}"));
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
