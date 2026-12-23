//! What Set up downloads: a short list of files, each checked against its SHA-256 before it gets
//! its name. Nothing is downloaded unless Set up was asked for.

use crate::hash::{hex, sha256};
use crate::{cancelled, index, shown};
use flint_core::http;
use std::fs;
use std::path::Path;

pub struct Download {
    /// The name in the moods folder.
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub const MODEL_NAME: &str = "mn20.onnx";

pub const DOWNLOADS: &[Download] = &[Download {
    name: MODEL_NAME,
    url: "https://huggingface.co/Divi19/vibe-embed/resolve/8732fc14f199cd3a55b373ea3891b98fc177522e/mn20_as/audio_encoder_int8.onnx",
    size: 35_325_949,
    sha256: index::MODEL,
}];

/// Whether Set up still has something to do. Sizes only: this is asked on every redraw, and the
/// hash is checked when the model is loaded.
pub fn needed(home: &Path) -> bool {
    DOWNLOADS.iter().any(|d| fs::metadata(home.join(d.name)).map_or(true, |m| m.len() != d.size))
}

/// Fetch one file to a path, giving it that name only if the check passes: [`http::get_to_file`].
type Get<'a> = dyn Fn(&Download, &Path, &dyn Fn(&Path) -> Result<(), String>) -> Result<(), String> + 'a;

/// Download whatever is missing or wrong into `home`.
pub fn set_up(home: &Path, stop: Option<&Path>) -> Result<(), String> {
    let _only = only_one(home)?;
    run(home, DOWNLOADS, &|download, target, check| {
        let mut said = u64::MAX;
        let mut progress = |done: u64, size: u64| {
            let megabytes = done / 1_000_000;
            if megabytes != said {
                said = megabytes;
                println!("{megabytes}/{} MB", size / 1_000_000);
            }
        };
        let cancel = || cancelled(stop).is_err();
        http::get_to_file(download.url, target, download.size, &mut progress, &cancel, check).map_err(|e| e.0)
    })
}

/// The window and a terminal can both ask: two downloads would write over each other. The system
/// lets go of the lock however the holder ends.
fn only_one(home: &Path) -> Result<fs::File, String> {
    fs::create_dir_all(home).map_err(shown(home))?;
    let path = home.join("setup.lock");
    let file = fs::File::create(&path).map_err(shown(&path))?;
    match file.try_lock() {
        Err(fs::TryLockError::WouldBlock) => Err("Set up is already running".into()),
        // A file system without locks: carry on, as one Set up does no harm.
        _ => Ok(file),
    }
}

fn run(home: &Path, downloads: &[Download], get: &Get) -> Result<(), String> {
    for d in downloads {
        let target = home.join(d.name);
        let right = |path: &Path| fs::read(path).is_ok_and(|data| hex(&sha256(&data)) == d.sha256);
        if right(&target) {
            println!("{} is already here and right: nothing to download", d.name);
            continue;
        }
        let host = d.url.split('/').nth(2).unwrap_or(d.url);
        println!("Downloading {}: {} MB from {host}", d.name, d.size / 1_000_000);
        get(d, &target, &|part| match right(part) {
            true => Ok(()),
            false => Err(format!("{}: the download is not the expected file (SHA-256), so it was removed", d.name)),
        })?;
    }
    println!("Moods is set up");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// The SHA-256 of "abc".
    const ABC: &[Download] = &[Download {
        name: "m.bin",
        url: "https://example.com/m.bin",
        size: 3,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    }];

    /// Stands in for the network: hands `body` over the way `get_to_file` does.
    fn serving<'a>(body: &'static [u8], calls: &'a Cell<u32>) -> Box<Get<'a>> {
        Box::new(move |_, target, check| {
            calls.set(calls.get() + 1);
            let part = target.with_extension("part");
            fs::write(&part, body).unwrap();
            let done = check(&part).and_then(|()| fs::rename(&part, target).map_err(|e| e.to_string()));
            let _ = fs::remove_file(part);
            done
        })
    }

    #[test]
    fn a_right_file_is_left_alone_and_a_wrong_one_replaced_or_refused() {
        let home = crate::tmpdir("setup").join("moods");
        let first = only_one(&home).unwrap();
        assert_eq!(only_one(&home).unwrap_err(), "Set up is already running");
        drop(first);
        only_one(&home).unwrap();
        let calls = Cell::new(0);
        run(&home, ABC, &serving(b"abc", &calls)).unwrap();
        run(&home, ABC, &serving(b"abc", &calls)).unwrap();
        assert_eq!(calls.get(), 1, "already there and right: nothing downloaded");
        fs::write(home.join("m.bin"), b"old").unwrap();
        run(&home, ABC, &serving(b"abc", &calls)).unwrap();
        assert_eq!((calls.get(), fs::read(home.join("m.bin")).unwrap()), (2, b"abc".to_vec()));
        fs::remove_file(home.join("m.bin")).unwrap();
        let refused = run(&home, ABC, &serving(b"abd", &calls)).unwrap_err();
        assert!(refused.contains("SHA-256"), "{refused}");
        assert!(!home.join("m.bin").exists(), "a wrong download never gets the name");
        fs::remove_dir_all(home.parent().unwrap()).unwrap();
    }

    #[test]
    fn set_up_is_needed_until_every_file_has_its_size() {
        let home = crate::tmpdir("needed");
        assert!(needed(&home));
        let file = fs::File::create(home.join(MODEL_NAME)).unwrap();
        assert!(needed(&home));
        file.set_len(35_325_949).unwrap();
        assert!(!needed(&home));
        fs::remove_dir_all(home).unwrap();
    }
}
