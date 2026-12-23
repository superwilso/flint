//! The Windows and browser jobs call the same fixed local-moods commands.
//! Only the standalone CLI accepts a custom model or output path.
use crate::job::{Settings, Update};
use std::{
    io::{BufRead, BufReader, Read},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Task {
    /// Download the model, once. Offered until it is there.
    SetUp,
    Analyse,
    Rebuild,
    Explore,
    Check,
    Send,
    Remove,
    Clear,
}
impl Task {
    pub fn library(self) -> bool {
        matches!(self, Self::Analyse | Self::Rebuild | Self::Explore)
    }
    pub fn player(self) -> bool {
        matches!(self, Self::Check | Self::Send | Self::Remove)
    }
    pub fn confirm(self) -> bool {
        matches!(self, Self::Remove | Self::Clear | Self::Send)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::SetUp => "Set up",
            Self::Analyse => "Analyse new music",
            Self::Rebuild => "Rebuild",
            Self::Explore => "Explore moods",
            Self::Check => "Check player",
            Self::Send => "Send to player",
            Self::Remove => "Remove from player",
            Self::Clear => "Clear PC cache",
        }
    }
    fn verb(self) -> &'static str {
        match self {
            Self::SetUp => "setup",
            Self::Analyse => "analyse",
            Self::Rebuild => "rebuild",
            Self::Explore => "explore",
            Self::Check | Self::Send => "send",
            Self::Remove => "remove",
            Self::Clear => "clear",
        }
    }
}

pub fn run(task: Task, s: &Settings, cancel: &AtomicBool, emit: &mut dyn FnMut(Update)) -> Result<String, String> {
    let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    cmd.args(["local-moods", task.verb()]);
    if task.library() {
        cmd.arg(&s.library);
    }
    if task.player() {
        cmd.args(&s.volumes);
    }
    if task.confirm() {
        cmd.arg("--apply");
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    // Cancellation is cooperative: the child stops between pieces of work and tidies up.
    let stop = flint_core::cache::default_dir().join(format!("mood-stop-{}", std::process::id()));
    std::fs::create_dir_all(stop.parent().unwrap()).map_err(|e| e.to_string())?;
    if stop.exists() {
        std::fs::remove_file(&stop).map_err(|e| e.to_string())?;
    }
    cmd.env("FLINT_MOOD_STOP", &stop);
    let mut child =
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).stdin(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let (tx, rx) = mpsc::channel();
    let pump = |stream: Box<dyn Read + Send>| {
        let tx = tx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        })
    };
    let stdout = pump(Box::new(child.stdout.take().unwrap()));
    let stderr = pump(Box::new(child.stderr.take().unwrap()));
    drop(tx);
    let mut stopped = false;
    let mut last = String::new();
    loop {
        if !stopped && cancel.load(Ordering::Relaxed) {
            stopped = std::fs::write(&stop, []).is_ok();
        }
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(line) => {
                let clean = line.replace(" / ", "/");
                if let Some((n, t)) = clean.split_whitespace().next().and_then(|p| p.split_once('/')) {
                    if let (Ok(n), Ok(t)) = (n.parse::<f32>(), t.parse::<f32>()) {
                        if t > 0.0 {
                            emit(Update::Progress(Some(n / t)));
                        }
                    }
                }
                last = line.clone();
                emit(Update::Say(line))
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => break,
        }
    }
    let _ = stdout.join();
    let _ = stderr.join();
    let ok = child.wait().map_err(|e| e.to_string())?.success();
    if stopped {
        let _ = std::fs::remove_file(stop);
    }
    if !ok {
        return Err(if stopped { "Cancelled".into() } else { last });
    }
    if task == Task::Explore {
        emit(Update::Open(flint_core::cache::default_dir().join("moods/explore.html").display().to_string()));
    }
    Ok(format!("{} complete", task.label()))
}
