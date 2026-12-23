//! Offline moods: the index, the analysis around a model, the transfer and the report.
//! The analysis takes the model as a function; `engine` is the one place that makes a real one.

pub mod analyse;
pub mod engine;
pub mod hash;
pub mod index;
pub mod report;
pub mod setup;
pub mod transfer;

use std::path::{Path, PathBuf};

/// The file whose existence asks a running job to stop (the window and the browser page set it).
pub fn stop_file() -> Option<PathBuf> {
    std::env::var_os("FLINT_MOOD_STOP").filter(|s| !s.is_empty()).map(PathBuf::from)
}

pub fn cancelled(stop: Option<&Path>) -> Result<(), String> {
    match stop {
        Some(path) if path.exists() => Err("Cancelled".into()),
        _ => Ok(()),
    }
}

fn shown(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |e| format!("{}: {e}", path.display())
}

#[cfg(test)]
fn tmpdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("flint-moods-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
