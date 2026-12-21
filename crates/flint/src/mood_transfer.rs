//! Match actual audio on mounted volumes. The worker publishes only on END.
use flint_core::{cache, library, sync};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const WORKER: &str = concat!(
    "TEMPLATE = r'''",
    include_str!("../../../tools/mood_explore.html"),
    "'''\n",
    include_str!("../../../tools/mood_transfer.py")
);

fn scan(out: &mut impl Write, root: &Path, volume: usize) -> Result<(), String> {
    let files = library::walk(root).map_err(|e| format!("{}: {e}", root.display()))?;
    for (i, path) in files.iter().enumerate() {
        if std::env::var_os("FLINT_MOOD_STOP").is_some_and(|p| Path::new(&p).exists()) {
            return Err("Cancelled".into());
        }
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
        writeln!(out, "{volume}\t{}\t{key}\t{rel}", before.0).map_err(|e| e.to_string())?;
        if (i + 1) % 250 == 0 {
            eprintln!("{} / {} checked", i + 1, files.len())
        }
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<(), String> {
    let cmd = &args[0];
    let index = args.get(1).ok_or("missing index")?;
    let mut python = if cfg!(windows) { "python" } else { "python3" };
    let mut roots = Vec::<PathBuf>::new();
    let mut worker = vec![cmd.as_str(), index.as_str()];
    let mut it = args[2..].iter().map(String::as_str);
    if cmd == "preview" {
        roots.push(it.next().ok_or("missing library")?.into())
    }
    while let Some(flag) = it.next() {
        if flag == "--explore" && cmd == "preview" {
            worker.extend([flag, args[2].as_str()]);
            continue;
        }
        if flag == "--apply" && cmd == "send" {
            worker.push(flag);
            continue;
        }
        let val = it.next().ok_or("missing argument")?;
        match flag {
            "--python" => {
                python = val;
                continue;
            }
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
            }
            "--seed" if cmd == "preview" => {}
            _ => return Err(format!("unexpected option {flag}")),
        }
        worker.extend([flag, val]);
    }
    if roots.is_empty() {
        return Err("missing --internal drive".into());
    }
    if roots.len() == 2 && roots[0].canonicalize().ok() == roots[1].canonicalize().ok() {
        return Err("choose two different drives".into());
    }
    let mut child = Command::new(python)
        .args(["-I", "-B", "-X", "utf8", "-c", WORKER])
        .args(worker)
        .arg("--pairs")
        .arg(cache::default_dir().join("moods/conversions.tsv"))
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start {python}: {e}"))?;
    let send = (|| {
        let mut pipe = child.stdin.take().unwrap();
        for (v, root) in roots.iter().enumerate() {
            scan(&mut pipe, root, v)?
        }
        writeln!(pipe, "END").map_err(|e| e.to_string())
    })();
    let result = child.wait().map_err(|e| e.to_string())?;
    send?;
    if !result.success() {
        return Err("Moods operation stopped".into());
    }
    Ok(())
}
