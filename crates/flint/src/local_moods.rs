//! The window and local browser use this narrow preset. They cannot choose an
//! executable or output path. The CLI still accepts explicit evaluation assets.
use flint_core::cache;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn remove_index(root: &Path) -> Result<(), String> {
    let home = root.join("cinder_moods");
    if !root.join("MUSIC").is_dir() || home.is_symlink() || !home.is_dir() {
        return Err("Choose the internal drive with an existing Moods transfer".into());
    }
    // Only remove our own known files. Never recursively delete user folders.
    let read = fs::read(home.join("current")).map_err(|e| e.to_string())?;
    if !matches!(read.as_slice(), b"a" | b"b") {
        return Err("Unrecognised Moods data".into());
    }
    for (name, signature) in
        [("a.map", b"CMAP001".as_slice()), ("b.map", b"CMAP001"), ("a.mood", b"CMOOD001"), ("b.mood", b"CMOOD001")]
    {
        let path = home.join(name);
        if path.is_symlink() || (path.exists() && !fs::read(&path).is_ok_and(|b| b.starts_with(signature))) {
            return Err(format!("Unrecognised file {name}"));
        }
    }
    for name in ["current", "a.map", "a.mood", "b.map", "b.mood"] {
        let path = home.join(name);
        if path.exists() {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn clear(dir: &Path) -> Result<(), String> {
    let vectors = dir.join("VE12P001");
    if vectors.is_symlink() || dir.is_symlink() {
        return Err("Unexpected cache path".into());
    }
    for entry in fs::read_dir(vectors).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        if path.extension().is_some_and(|ext| ext == "vec")
            && path
                .file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            && !path.is_symlink()
        {
            fs::remove_file(path).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let args = args.iter().map(String::as_str).collect::<Vec<_>>();
    let (verb, tail) = args.split_first().ok_or(super::USAGE)?;
    let apply = tail.last() == Some(&"--apply");
    let paths = if apply { &tail[..tail.len() - 1] } else { tail };
    if paths.iter().any(|s| s.is_empty() || s.starts_with('-')) {
        return Err("Expected a folder or drive".into());
    }
    let home = cache::default_dir().join("moods");
    let local = |name: &str| home.join(name).display().to_string();
    let exe = if cfg!(windows) { "runtime/Scripts/python.exe" } else { "runtime/bin/python" };
    let python = if home.join(exe).is_file() {
        local(exe)
    } else if cfg!(windows) {
        "python".into()
    } else {
        "python3".into()
    };
    let index = local("library.mood");
    match (*verb, paths, apply) {
        ("analyse" | "rebuild", [dir], false) => {
            if !home.join("mn20.onnx").is_file() || !home.join("presets.npy").is_file() {
                return Err(format!("Install the optional Moods assets in {}", home.display()));
            }
            let mut options = vec![
                dir.to_string(),
                "--model".into(),
                local("mn20.onnx"),
                "--presets".into(),
                local("presets.npy"),
                "--out".into(),
                index,
                "--python".into(),
                python,
            ];
            if *verb == "rebuild" {
                options.push("--rebuild".into())
            }
            super::moods_cmd::run(&options)
        }
        ("explore", [dir], false) => {
            super::mood_transfer::run(&[
                "preview".into(),
                index,
                dir.to_string(),
                "--explore".into(),
                "--python".into(),
                python,
            ])?;
            #[cfg(not(windows))]
            {
                let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
                let _ = std::process::Command::new(opener).arg(local("explore.html")).spawn();
            }
            Ok(())
        }
        ("send", [drive] | [drive, _], _) => {
            let mut task =
                vec!["send".into(), index, "--internal".into(), drive.to_string(), "--python".into(), python];
            if let Some(card) = paths.get(1) {
                task.extend(["--sd".into(), card.to_string()]);
            }
            if apply {
                task.push("--apply".into())
            }
            super::mood_transfer::run(&task)
        }
        ("remove", [drive] | [drive, _], true) => remove_index(&PathBuf::from(drive)),
        ("clear", [], true) => clear(&home),
        _ => Err("Check the Moods action, folder and drive selection".into()),
    }
}
