//! Only one Flint copies to a player at a time: the window, the command line and the background
//! sync. The locks are the operating system's file locks, so one a killed Flint held is free the
//! moment it dies.
//!
//! There is one lock per drive, named after its pairing marker so that a drive letter and a Wi-Fi
//! address of the same player are one lock, or after its path when it has none.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

/// In the temporary folder, not the data folder: tests copy to pretend players and must not write
/// into the owner's Flint folder.
// ponytail: a Flint started with its own TMPDIR would not see the others.
fn file_of(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("flint-drive-{name}.lock"))
}

fn name_of(volume: &Path) -> String {
    let root = crate::stats::drive_root(volume);
    match crate::watch::marker(&root) {
        Some((id, role)) => format!("{id}-{role}"),
        None => {
            let mut h = DefaultHasher::new();
            root.hash(&mut h);
            format!("{:016x}", h.finish())
        }
    }
}

fn open(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

/// A locked file, unlocked when dropped. Said out loud rather than left to the close: a child
/// being started on another thread has the file open for a moment too.
pub struct Locked(File);

impl Drop for Locked {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Lock `path` for as long as the value returned lives. `None`: someone else has it.
pub fn exclusive(path: &Path) -> io::Result<Option<Locked>> {
    let f = open(path)?;
    match f.try_lock() {
        Ok(()) => Ok(Some(Locked(f))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(e),
    }
}

/// The drives this process holds: how often, and the lock.
type Held = HashMap<String, (usize, Locked)>;

fn held() -> MutexGuard<'static, Held> {
    static HELD: std::sync::OnceLock<Mutex<Held>> = std::sync::OnceLock::new();
    HELD.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// Held while copying to these drives. Taking one again in the same process is free.
pub struct Drives(Vec<String>);

pub fn drives<'a>(volumes: impl IntoIterator<Item = &'a Path>) -> io::Result<Drives> {
    // Dropped, and so released, if a later drive is taken.
    let mut taken = Drives(Vec::new());
    for volume in volumes {
        let name = name_of(volume);
        let mut held = held();
        match held.get_mut(&name) {
            Some(h) => h.0 += 1,
            None => {
                let file = exclusive(&file_of(&name))?.ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::WouldBlock,
                        "another Flint is copying to the player; try again when it is done",
                    )
                })?;
                held.insert(name.clone(), (1, file));
            }
        }
        drop(held);
        taken.0.push(name);
    }
    Ok(taken)
}

impl Drives {
    /// Note that a copy runs now, for [`stamp`].
    pub fn touch(&self) {
        let held = held();
        for name in &self.0 {
            if let Some((_, file)) = held.get(name) {
                let _ = file.0.set_modified(SystemTime::now());
            }
        }
    }
}

impl Drop for Drives {
    fn drop(&mut self) {
        let mut held = held();
        for name in &self.0 {
            if let Some(h) = held.get_mut(name) {
                h.0 -= 1;
                if h.0 == 0 {
                    held.remove(name);
                }
            }
        }
    }
}

/// When a copy last ran on this PC to the player paired as `id`, in nanoseconds; 0 if never. The
/// background sync looks at the player again after a copy made by hand.
pub fn stamp(id: &str) -> u64 {
    (0..2)
        .filter_map(|role| std::fs::metadata(file_of(&format!("{id}-{role}"))).and_then(|m| m.modified()).ok())
        .filter_map(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as u64)
        .max()
        .unwrap_or(0)
}
