//! Running Sony's SensMe engine over one track: FFmpeg decodes, `sensme-helper` analyses.
//!
//! ```text
//! ffmpeg -i <track> -f s16le -ac 2 -ar 44100 -  ──pipe──►  sensme-helper <MMLib11.dll>  ──► SMFMF bytes
//! ```
//!
//! The engine (`MMLib11.dll`) is Sony's, ships with Music Center for PC, and is not redistributed:
//! Flint finds the installed copy. It is a 32-bit COM DLL, which is why the helper is a separate
//! 32-bit program rather than code in Flint itself. The helper's contract is in
//! `crates/sensme-helper/src/main.rs`.

use std::env;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

/// Where Music Center for PC 2.x installs the engine.
/// Sony's own page for Music Center for PC, which installs the engine. Flint sends people there
/// rather than carrying or fetching the engine: it is Sony's code, and Sony gives it away itself.
pub const MUSIC_CENTER_URL: &str = "https://www.sony.net/smc4pc/";
pub const FFMPEG_URL: &str = "https://ffmpeg.org/download.html";

/// Sony's engine, where Flint would use it from.
pub fn locate_engine_dll() -> Option<PathBuf> {
    from_env("FLINT_MMLIB").or_else(|| Some(PathBuf::from(MUSIC_CENTER_ENGINE)).filter(|p| p.is_file()))
}

pub const MUSIC_CENTER_ENGINE: &str = r"C:\Program Files (x86)\Sony\Music Center\AVLib\MMLib11.dll";

#[derive(Clone, Debug)]
pub struct Engine {
    pub ffmpeg: PathBuf,
    pub helper: PathBuf,
    pub dll: PathBuf,
    /// Engine parameter overrides, `id=value`, passed through to the helper.
    pub params: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub smfmf: Vec<u8>,
    /// `key=value` lines the helper reported on stderr (engine version, timings, result 88, …).
    pub info: Vec<(String, String)>,
}

fn exe(name: &str) -> OsString {
    if cfg!(windows) {
        format!("{name}.exe").into()
    } else {
        name.into()
    }
}

fn on_path(name: &str) -> Option<PathBuf> {
    let file = exe(name);
    env::split_paths(&env::var_os("PATH")?).map(|d| d.join(&file)).find(|p| p.is_file())
}

fn from_env(var: &str) -> Option<PathBuf> {
    env::var_os(var).map(PathBuf::from).filter(|p| p.is_file())
}

/// A child with no console window of its own. Flint's window is a GUI program with no console, and
/// Windows gives a console program started from one a NEW window — so without this every track
/// analysed or checked would flash a black box on the screen. Every child here talks through pipes
/// only, so it loses nothing by not having one.
pub fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// FFmpeg alone, for work that does not need Sony's engine (the lossless check).
pub fn locate_ffmpeg() -> Result<PathBuf, String> {
    first_ffmpeg(from_env("FLINT_FFMPEG"), on_path("ffmpeg"), env::var_os("LOCALAPPDATA"))
        .ok_or_else(|| format!("FFmpeg was not found. Install it (for example `{WINGET_FFMPEG}`) or set FLINT_FFMPEG."))
}

/// The one named, else the one on PATH, else the one winget linked since Flint started.
fn first_ffmpeg(
    named: Option<PathBuf>,
    on_path: Option<PathBuf>,
    local: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    named.or(on_path).or_else(|| winget_link(local))
}

/// What installs FFmpeg on Windows, typed into a terminal.
pub const WINGET_FFMPEG: &str = "winget install Gyan.FFmpeg";

/// Where winget puts FFmpeg's link. An install changes PATH only for programs started afterwards,
/// so looking here finds it without a restart of Flint.
fn winget_link(local: Option<std::ffi::OsString>) -> Option<PathBuf> {
    let link = PathBuf::from(local?).join("Microsoft").join("WinGet").join("Links").join(exe("ffmpeg"));
    Some(link).filter(|p| p.is_file())
}

/// The helper carried inside Flint's own exe, written to Flint's data folder when it is missing or
/// differs. It has to be a file: it is a 32-bit program and Flint is not, so it runs as a child.
#[cfg(feature = "embed-helper")]
fn embedded_helper() -> Option<PathBuf> {
    const HELPER: &[u8] = include_bytes!(env!("FLINT_HELPER_EXE"));
    let dir = crate::cache::default_dir();
    let path = dir.join(exe("sensme-helper"));
    if std::fs::read(&path).ok().as_deref() != Some(HELPER) {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&path, HELPER).ok()?;
    }
    Some(path)
}

#[cfg(not(feature = "embed-helper"))]
fn embedded_helper() -> Option<PathBuf> {
    None
}

impl Engine {
    /// Find FFmpeg, the helper and the engine. `FLINT_FFMPEG`, `FLINT_HELPER` and `FLINT_MMLIB`
    /// override each; otherwise FFmpeg comes from PATH, the helper from beside Flint's own exe or
    /// from inside it, and the engine from Music Center's install folder. The error says what is missing and what to do.
    pub fn locate() -> Result<Engine, String> {
        let ffmpeg = locate_ffmpeg()?;
        let beside = env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(exe("sensme-helper"))));
        let helper = from_env("FLINT_HELPER")
            .or(beside.filter(|p| p.is_file()))
            .or_else(embedded_helper)
            .ok_or("sensme-helper.exe was not found next to Flint (or set FLINT_HELPER).")?;
        let dll = locate_engine_dll().ok_or(
            "Sony's analysis engine was not found. SensMe needs Music Center for PC installed \
                 (it provides AVLib\\MMLib11.dll), or set FLINT_MMLIB to that file.",
        )?;
        Ok(Engine { ffmpeg, helper, dll, params: Vec::new() })
    }

    pub fn analyse(&self, track: &Path) -> Result<Analysis, String> {
        let mut decode = quiet(&mut Command::new(&self.ffmpeg))
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-i"])
            .arg(track)
            .args(["-vn", "-f", "s16le", "-acodec", "pcm_s16le", "-ac", "2", "-ar", "44100", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start FFmpeg: {e}"))?;
        let pcm = decode.stdout.take().expect("piped");
        let mut helper = quiet(&mut Command::new(&self.helper))
            .arg(&self.dll)
            .args(&self.params)
            .stdin(Stdio::from(pcm))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("could not start sensme-helper: {e}"))?;

        let drain = |mut r: Box<dyn Read + Send>| {
            thread::spawn(move || {
                let mut s = Vec::new();
                let _ = r.read_to_end(&mut s);
                String::from_utf8_lossy(&s).into_owned()
            })
        };
        let ffmpeg_err = drain(Box::new(decode.stderr.take().expect("piped")));
        let helper_err = drain(Box::new(helper.stderr.take().expect("piped")));
        let mut smfmf = Vec::new();
        helper
            .stdout
            .take()
            .expect("piped")
            .read_to_end(&mut smfmf)
            .map_err(|e| format!("reading the helper's result: {e}"))?;

        let helper_status = helper.wait().map_err(|e| e.to_string())?;
        let decode_status = decode.wait().map_err(|e| e.to_string())?;
        let ffmpeg_err = ffmpeg_err.join().unwrap_or_default();
        let helper_err = helper_err.join().unwrap_or_default();

        if !decode_status.success() {
            return Err(format!("FFmpeg could not decode {}: {}", track.display(), ffmpeg_err.trim()));
        }
        if !helper_status.success() {
            return Err(format!("the SensMe engine failed on {}: {}", track.display(), helper_err.trim()));
        }
        let info = helper_err
            .lines()
            .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_string(), v.trim().to_string())))
            .collect();
        crate::smfmf::parse(&smfmf).map_err(|e| format!("the engine's result is malformed: {e}"))?;
        Ok(Analysis { smfmf, info })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffmpeg_installed_by_winget_is_found_where_it_links_it() {
        let local = env::temp_dir().join(format!("flint-winget-{}", std::process::id()));
        let links = local.join("Microsoft").join("WinGet").join("Links");
        std::fs::create_dir_all(&links).unwrap();
        let find = |named: Option<&str>| first_ffmpeg(named.map(PathBuf::from), None, Some(local.clone().into()));
        assert_eq!(find(None), None);
        std::fs::write(links.join(exe("ffmpeg")), b"").unwrap();
        assert_eq!(find(None), Some(links.join(exe("ffmpeg"))));
        assert_eq!(find(Some("mine")), Some("mine".into()), "one named by hand wins");
        std::fs::remove_dir_all(&local).unwrap();
    }
}
