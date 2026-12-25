//! The background sync: `flint watch`. It copies new and changed music to the one player the
//! owner paired, when its drive appears or its Wi-Fi share answers.
//!
//! By itself it copies over USB. Over Wi-Fi it copies only while the player says it is charging
//! (`watch_wifi.rs`), which today's Cinder cannot.
//!
//! It only ever adds. Anything a person should see first (a removal, a first copy, a plan far
//! from the last one) is left for **Copy** in the window, and said.
//!
//! An idle watcher walks the music folder every five minutes and does nothing else: the player is
//! looked for only when there is something to send. A share that is asked keeps the player's
//! Wi-Fi awake, so asking for nothing would drain its battery.

use std::collections::{BTreeSet, HashSet};
use std::fs::{self, OpenOptions};
use std::hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::{apply, cache, lock, shared, space, stats, sync};

#[path = "watch_wifi.rs"]
mod wifi;
use wifi::{charging, ASK_AGAIN};
pub use wifi::{over_network, probe, split_address, Reach};

/// At the top of each paired drive: `<id> <0 internal | 1 card>`. Nothing is written to a drive
/// that does not carry it.
pub const MARKER: &str = "flint-pair.txt";
pub const CONF: &str = "watch.conf";
pub const STATUS: &str = "watch-status.txt";
pub const LOG: &str = "watch.log";
const STATE: &str = "watch-state.txt";
/// What the run in hand is writing, so a run cut short can finish its own files.
const PENDING: &str = "watch-pending.tsv";
const STOP: &str = "watch.stop";
const ONLY_ONE: &str = "watch.lock";

/// More than this and a person looks first: about 40 albums is an ordinary evening's ripping,
/// more is a retagged library or a new folder, and hours of Wi-Fi and battery.
pub const MOST_FILES: usize = 500;
pub const MOST_BYTES: u64 = 10 * 1024 * 1024 * 1024;
/// How many of Flint's files may be gone from the music folder before nothing is copied: the
/// larger of this and a tenth of what is on the player. A half-mounted folder looks like that.
pub const MOST_MISSING: usize = 20;
/// The log is this long at most, plus one old one.
const LOG_BYTES: u64 = 256 * 1024;
/// A dead connection fails every copy, each after a long wait.
const FAILURES_IN_A_ROW: usize = 3;

const TICK: Duration = Duration::from_secs(5);
/// How often the music folder is walked: with something pending, and without.
const WALK_PENDING: u64 = 60;
const WALK_IDLE: u64 = 300;
/// How long to leave a player that did not answer: doubles from the first to the second.
const BACK_OFF: (u64, u64) = (15, 300);

/// The player the owner set up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pairing {
    pub id: String,
    /// The drives as they were given at setup, internal memory first. A drive letter may change:
    /// the marker says which is which.
    pub volumes: Vec<PathBuf>,
    /// The share's address as the player shows it. It holds the share's secret code: never
    /// print or log it.
    pub wifi: Option<String>,
    /// Given at setup; `None` follows the window.
    pub library: Option<PathBuf>,
    pub playlists: Option<PathBuf>,
    pub gb: Vec<Option<f64>>,
    pub no_sensme: bool,
    pub no_extras: bool,
}

/// What to copy: the window's folders and switches, with the pairing's on top.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// Empty when none has been chosen.
    pub library: PathBuf,
    pub playlists: Option<PathBuf>,
    pub sensme: bool,
    pub extras: bool,
    pub gb: Vec<Option<f64>>,
}

impl Pairing {
    pub fn choice(&self, mut window: Choice) -> Choice {
        if let Some(l) = &self.library {
            window.library.clone_from(l);
        }
        if let Some(p) = &self.playlists {
            window.playlists = Some(p.clone());
        }
        if !self.gb.is_empty() {
            window.gb.clone_from(&self.gb);
        }
        window.sensme &= !self.no_sensme;
        window.extras &= !self.no_extras;
        window
    }

    /// Strings that must not reach a log, a status or a message: the share's code.
    fn secrets(&self) -> Vec<String> {
        let from_address = self.wifi.as_deref().and_then(split_address).map(|(_, code)| code);
        let from_folders = self.volumes.iter().filter_map(|v| {
            let v = v.to_string_lossy().into_owned();
            let code = v.strip_prefix(r"\\")?.split('\\').nth(1)?;
            Some(code.trim_end_matches("-sd").to_string())
        });
        from_address.into_iter().chain(from_folders).filter(|s| !s.is_empty()).collect()
    }

    /// `text` without the share's code.
    pub fn redact(&self, text: &str) -> String {
        self.secrets().iter().fold(text.to_string(), |t, s| t.replace(s.as_str(), "…"))
    }
}

/// Where the watcher keeps things, and how it finds drives. Tests give their own.
pub struct Env<'a> {
    pub data: PathBuf,
    /// The analysis cache.
    pub cache: PathBuf,
    /// Drives that are mounted now, where a paired one may be.
    pub drives: &'a dyn Fn() -> Vec<PathBuf>,
    /// The folders this system reaches a share address at ([`sync::player_shares`]).
    pub shares: &'a dyn Fn(&str) -> Result<Vec<PathBuf>, String>,
    /// Is this folder reached over the network ([`over_network`])? Such a folder is not a cable.
    pub network: &'a dyn Fn(&Path) -> bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The player has what it should.
    Done,
    /// Waits for a click: nothing more is tried until something changes.
    Held,
    /// Not now: tried again by itself.
    Later,
    /// Over Wi-Fi only, and the player says it is not charging: asked again in a while.
    Battery,
    /// Over Wi-Fi only, and the player does not say whether it is charging: not asked again until
    /// something changes.
    Unsaid,
}

impl State {
    /// As `watch-status.txt` has it.
    fn word(self) -> &'static str {
        match self {
            State::Done => "done",
            State::Held | State::Unsaid => "held",
            State::Later | State::Battery => "later",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub state: State,
    pub message: String,
}

fn report(state: State, message: impl Into<String>) -> Report {
    Report { state, message: message.into() }
}

// ── Pairing ──────────────────────────────────────────────────────────────────────────────────────

pub(crate) fn marker(root: &Path) -> Option<(String, usize)> {
    let text = fs::read_to_string(root.join(MARKER)).ok()?;
    let (id, role) = text.trim().split_once(' ')?;
    Some((id.to_string(), role.parse().ok()?))
}

/// A file only this user can read, replaced whole.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    let tmp = path.with_extension("partial");
    let _ = fs::remove_file(&tmp);
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&tmp)?.write_all(text.as_bytes())?;
    fs::rename(&tmp, path)
}

pub fn load(data: &Path) -> Option<Pairing> {
    let text = fs::read_to_string(data.join(CONF)).ok()?;
    let mut p = Pairing::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k {
            "id" => p.id = v.to_string(),
            "volume" => p.volumes.push(v.into()),
            "wifi" => p.wifi = Some(v.to_string()),
            "library" => p.library = Some(v.into()),
            "playlists" => p.playlists = Some(v.into()),
            "gb" => p.gb.push(v.parse().ok()),
            "no_sensme" => p.no_sensme = v == "1",
            "no_extras" => p.no_extras = v == "1",
            _ => {}
        }
    }
    (!p.id.is_empty() && !p.volumes.is_empty()).then_some(p)
}

/// Set up the player at `p.volumes` (each must be there): mark its drives, and remember it.
pub fn pair(data: &Path, mut p: Pairing) -> Result<Pairing, String> {
    if p.volumes.is_empty() || p.volumes.len() > 2 {
        return Err("give the player's drive, and its card's if it has one".into());
    }
    let roots: Vec<PathBuf> = p.volumes.iter().map(|v| stats::drive_root(v)).collect();
    if roots.len() == 2 && roots[0] == roots[1] {
        return Err("the drive and the card are the same place".into());
    }
    p.id = format!("{:016x}", RandomState::new().hash_one((SystemTime::now(), std::process::id())));
    if let Some(missing) = p.volumes.iter().find(|v| !v.is_dir()) {
        return Err(p.redact(&format!("{} is not there: connect the player first", missing.display())));
    }
    for (role, root) in roots.iter().enumerate() {
        cache::write_atomic(&root.join(MARKER), format!("{} {role}\n", p.id).as_bytes())
            .map_err(|e| p.redact(&format!("{}: {e}", root.display())))?;
    }
    let mut text = format!("id={}\n", p.id);
    let mut put = |k: &str, v: String| {
        if !v.contains(['\n', '\r']) {
            text.push_str(&format!("{k}={v}\n"));
        }
    };
    p.volumes.iter().for_each(|v| put("volume", v.display().to_string()));
    p.wifi.iter().for_each(|v| put("wifi", v.clone()));
    p.library.iter().for_each(|v| put("library", v.display().to_string()));
    p.playlists.iter().for_each(|v| put("playlists", v.display().to_string()));
    p.gb.iter().for_each(|v| put("gb", v.map_or("auto".into(), |g| g.to_string())));
    put("no_sensme", u8::from(p.no_sensme).to_string());
    put("no_extras", u8::from(p.no_extras).to_string());
    fs::create_dir_all(data).map_err(|e| format!("{}: {e}", data.display()))?;
    write_private(&data.join(CONF), &text).map_err(|e| format!("{}: {e}", data.display()))?;
    for old in [STATE, PENDING, STATUS] {
        let _ = fs::remove_file(data.join(old));
    }
    Ok(p)
}

/// Undo [`pair`]. The markers go too where the drives are connected.
pub fn forget(env: &Env) -> bool {
    let Some(p) = load(&env.data) else { return false };
    for root in (env.drives)().into_iter().chain(p.volumes.iter().map(|v| stats::drive_root(v))) {
        if marker(&root).is_some_and(|(id, _)| id == p.id) {
            let _ = fs::remove_file(root.join(MARKER));
        }
    }
    for f in [CONF, STATE, PENDING, STATUS] {
        let _ = fs::remove_file(env.data.join(f));
    }
    true
}

/// Where the drives may be: where they were at setup and the drives mounted now.
fn mounted(env: &Env, p: &Pairing) -> Vec<PathBuf> {
    p.volumes.iter().map(|v| stats::drive_root(v)).chain((env.drives)()).collect()
}

/// Those of [`mounted`] on a cable: a folder reached over the network is not touched until the
/// player has said it is charging.
fn cables(env: &Env, p: &Pairing) -> Vec<PathBuf> {
    mounted(env, p).into_iter().filter(|v| !(env.network)(v)).collect()
}

/// The paired drives among `candidates`, internal first. `Err` says how many were found when not
/// all were.
fn find(p: &Pairing, candidates: &[PathBuf]) -> Result<Vec<PathBuf>, usize> {
    let mut out = Vec::new();
    for (role, given) in p.volumes.iter().enumerate() {
        let root = stats::drive_root(given);
        let found = candidates.iter().find(|c| marker(c).is_some_and(|(id, r)| id == p.id && r == role));
        if let Some(found) = found {
            // Given as the drive's MUSIC folder: the same folder on wherever the drive is now.
            out.push(match given.file_name() {
                Some(music) if root != *given => found.join(music),
                _ => found.clone(),
            });
        }
    }
    if out.len() == p.volumes.len() {
        Ok(out)
    } else {
        Err(out.len())
    }
}

/// Drive letters of disks (not network drives, which would be asked over Wi-Fi every few
/// seconds, and not CD drives).
#[cfg(windows)]
pub fn local_drives() -> Vec<PathBuf> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn SetErrorMode(mode: u32) -> u32;
    }
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    // No "there is no disk in the drive" box for an empty card reader.
    unsafe { SetErrorMode(1) };
    (b'C'..=b'Z')
        .filter_map(|letter| {
            let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
            // Safety: a NUL-terminated string that lives through the call.
            matches!(unsafe { GetDriveTypeW(root.as_ptr()) }, REMOVABLE | FIXED)
                .then(|| PathBuf::from(format!("{}:\\", char::from(letter))))
        })
        .collect()
}

#[cfg(not(windows))]
pub fn local_drives() -> Vec<PathBuf> {
    let user = std::env::var("USER").unwrap_or_default();
    let parents = if cfg!(target_os = "macos") {
        vec!["/Volumes".to_string()]
    } else {
        vec![format!("/media/{user}"), format!("/run/media/{user}"), "/media".into(), "/mnt".into()]
    };
    parents.iter().flat_map(|p| fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path())).collect()
}

// ── Finding the drives ───────────────────────────────────────────────────────────────────────────

/// The paired drives, over the cable first and then over Wi-Fi. With them, the address that was
/// used, if it was Wi-Fi.
///
/// This is the only way the background sync reaches a player over Wi-Fi, and the only place that
/// lets it: nothing over the network is touched unless the player says it is charging.
fn locate<'a>(env: &Env, p: &'a Pairing) -> Result<(Vec<PathBuf>, Option<&'a str>), Report> {
    let found = match find(p, &cables(env, p)) {
        Ok(v) => return Ok((v, None)),
        Err(n) => n,
    };
    let card = || report(State::Later, "the player's SD card is not there, so nothing is copied");
    let Some(address) = &p.wifi else {
        return Err(if found > 0 { card() } else { report(State::Later, "the player is not connected") });
    };
    let later = |m: &str| Err(report(State::Later, m));
    let gone = "the player does not answer (not connected, or its Wi-Fi is off)";
    match probe(address) {
        Reach::Here => {}
        _ if found > 0 => return Err(card()),
        Reach::Gone => return later(gone),
        Reach::Busy => return later("the player is on USB storage: Wi-Fi copies wait"),
        Reach::Locked => return later("the player's share is locked for a minute after wrong codes"),
        Reach::Stranger => return later("something else answers at the player's address: has it changed?"),
        Reach::BadCode => {
            return Err(report(
                State::Held,
                "the player refuses the code in its address: set the background sync up again",
            ))
        }
    }
    match charging(address) {
        Some(Some(true)) => {}
        Some(Some(false)) => return Err(report(State::Battery, "the player is not charging: Wi-Fi copies wait")),
        Some(None) => return Err(report(State::Unsaid, "cannot tell if the player is charging: use USB")),
        None => return later(gone),
    }
    // A player set up with its card is asked for the card's share too, however the address was given.
    let both = match p.volumes.len() {
        2 => format!("{}(-sd)", address.trim().trim_end_matches("(-sd)")),
        _ => address.clone(),
    };
    // Shares the owner has mounted (Linux, macOS, a mapped drive letter) are as good.
    let own = mounted(env, p).into_iter().filter(|v| (env.network)(v));
    let shares: Vec<PathBuf> = match (env.shares)(&both) {
        Ok(s) => s.into_iter().chain(own).collect(),
        Err(e) => {
            let own: Vec<PathBuf> = own.collect();
            if find(p, &own).is_err() {
                return Err(report(State::Held, p.redact(&e)));
            }
            own
        }
    };
    find(p, &shares).map(|v| (v, Some(address.as_str()))).map_err(|_| {
        report(State::Later, "the player answers, but its drive or its card is not there, or is not the one set up")
    })
}

// ── One pass ─────────────────────────────────────────────────────────────────────────────────────

fn pending(data: &Path) -> HashSet<(usize, String)> {
    fs::read_to_string(data.join(PENDING))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('\t').and_then(|(v, rel)| Some((v.parse().ok()?, rel.to_string()))))
        .collect()
}

fn save_pending<'a>(data: &Path, files: impl Iterator<Item = &'a (usize, String)>) {
    let text: String = files.map(|(v, rel)| format!("{v}\t{rel}\n")).collect();
    let _ = if text.is_empty() {
        fs::remove_file(data.join(PENDING))
    } else {
        cache::write_atomic(&data.join(PENDING), text.as_bytes())
    };
}

fn is_partial(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name.starts_with('.') && name.ends_with(sync::PARTIAL_SUFFIX)
}

/// Every track line of a playlist's file is still in `tracks`.
fn keeps_every_line(on_player: &str, tracks: &[String]) -> bool {
    let new: BTreeSet<&str> = tracks.iter().map(String::as_str).collect();
    on_player.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).all(|l| new.contains(l))
}

/// What was left for a person, for the end of a message.
#[derive(Default)]
struct Left {
    removals: usize,
    on_player: usize,
    playlists: usize,
    albums: usize,
}

impl Left {
    fn words(&self) -> String {
        [
            (self.removals, "removal waits for a click", "removals wait for a click"),
            (
                self.on_player,
                "file changed on the player left as it is (Copy does it)",
                "files changed on the player left as they are (Copy does them)",
            ),
            (
                self.playlists,
                "playlist that would lose tracks, or is not Flint's, waits for a click",
                "playlists that would lose tracks, or are not Flint's, wait for a click",
            ),
            (self.albums, "album does not fit", "albums do not fit"),
        ]
        .iter()
        .filter(|(n, ..)| *n > 0)
        .map(|&(n, one, many)| format!("; {n} {}", if n == 1 { one } else { many }))
        .collect()
    }
}

/// Look for the paired player and copy what is new or changed. `log` gets each file.
pub fn pass(env: &Env, p: &Pairing, choice: &Choice, log: &mut dyn FnMut(&str)) -> Report {
    let mut r = run_pass(env, p, choice, &mut |line| log(&p.redact(line)));
    r.message = p.redact(&r.message);
    r
}

fn run_pass(env: &Env, p: &Pairing, choice: &Choice, log: &mut dyn FnMut(&str)) -> Report {
    let held = |m: String| report(State::Held, m);
    let library = choice.library.as_path();
    if library.as_os_str().is_empty() {
        return held("no music folder has been chosen".into());
    }
    if !library.is_dir() {
        return report(State::Later, format!("the music folder is not there: {}; nothing touched", library.display()));
    }
    let (roots, over_wifi) = match locate(env, p) {
        Ok(r) => r,
        Err(r) => return r,
    };
    // Held from the plan to the last copy, so no other Flint changes the player in between.
    let _one = match lock::drives(roots.iter().map(PathBuf::as_path)) {
        Ok(l) => l,
        Err(e) => return report(State::Later, e.to_string()),
    };
    let mut analysis = match cache::Cache::open(&env.cache) {
        Ok(c) => c,
        Err(e) => return report(State::Later, format!("{}: {e}", env.cache.display())),
    };
    let confirmed = shared::Answers::load(&env.cache).confirmed(library);
    let pairs = if confirmed.is_empty() {
        confirmed
    } else {
        match sync::scan_library(library) {
            Ok(source) => shared::holding(&shared::suggest(library, &source), &confirmed),
            Err(e) => return report(State::Later, format!("{}: {e}", library.display())),
        }
    };
    let request = sync::Request {
        library,
        volumes: &roots,
        budget_gb: &choice.gb,
        playlists: choice.playlists.as_deref(),
        sensme: choice.sensme,
        extras: choice.extras,
        shared: &pairs,
    };
    let mut in_library = 0;
    let prepared = sync::prepare(&request, &mut analysis, &mut |n| {
        if let sync::Note::Library { files, .. } = n {
            in_library = files;
        }
    });
    let sync::Prepared { mut plan, volumes, mut manifests, .. } = match prepared {
        Ok(p) => p,
        Err(e) => return report(State::Later, e),
    };

    if in_library == 0 {
        return held("the music folder has no music in it; nothing touched".into());
    }
    if manifests.iter().all(|m| m.records.is_empty()) {
        return held("this player has not had a first copy: look at it and press Copy in Flint".into());
    }
    let owned: usize = manifests.iter().map(|m| m.records.len()).sum();
    let gone = plan.stale_files.iter().filter(|(_, rel)| !is_partial(rel)).count() + plan.stale_playlists.len();
    if gone > MOST_MISSING.max(owned / 10) {
        return held(format!(
            "{gone} of the {owned} files Flint put on the player are no longer in the music folder: \
             is the folder complete? Nothing is copied until you press Copy"
        ));
    }
    let mut left = Left { removals: gone, albums: plan.skipped.len(), ..Left::default() };

    // What may be copied by itself: new music, and changed music over Flint's own copy.
    let ours = pending(&env.data);
    let before = plan.copies.len();
    plan.copies.retain(|c| {
        if ours.contains(&(c.volume, c.rel.clone())) {
            return true;
        }
        let there = apply::device_path(&volumes[c.volume].root, &c.rel).exists();
        match manifests[c.volume].records.get(&c.rel) {
            // Deleted on the player and unchanged here: it is not ours to put back.
            Some(r) => {
                there
                    || r.source_size != c.source_size
                    || c.source_mtime > r.source_mtime + sync::MTIME_TOLERANCE_SECONDS
            }
            // A file Flint did not write is not replaced; a file on the other drive would end
            // up on both.
            None => !there && !manifests.iter().any(|m| m.records.contains_key(&c.rel)),
        }
    });
    left.on_player = before - plan.copies.len();
    let changed = apply::playlists_to_write(&plan, &volumes);
    plan.playlists.retain(|name, (v, tracks)| match fs::read_to_string(volumes[*v].root.join(name)) {
        Ok(old) => manifests[*v].records.contains_key(name) && keeps_every_line(&old, tracks),
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    });
    left.playlists = changed.iter().filter(|name| !plan.playlists.contains_key(*name)).count();
    plan.shared_lists.retain(|(_, body)| body.is_some());
    plan.stale_files.retain(|(_, rel)| is_partial(rel));
    plan.stale_playlists.clear();

    let bytes: u64 = plan.copies.iter().map(|c| c.source_size).sum();
    if plan.copies.len() > MOST_FILES || bytes > MOST_BYTES {
        return held(format!(
            "{} file{} ({}) to copy is more than Flint sends by itself: press Copy in Flint",
            plan.copies.len(),
            crate::plural(plan.copies.len()),
            space::human(bytes)
        ));
    }
    for (i, v) in volumes.iter().enumerate() {
        let need = plan.bytes_to_copy(i);
        if need > 0 && space::free_bytes(&v.root).is_some_and(|free| need + sync::HEADROOM_BYTES > free) {
            return held(format!("not enough room on the player for {} until things are removed", space::human(need)));
        }
    }

    if plan.copies.is_empty()
        && plan.stale_files.is_empty()
        && plan.shared_lists.is_empty()
        && plan.kept.is_empty()
        && apply::playlists_to_write(&plan, &volumes).is_empty()
    {
        save_pending(&env.data, std::iter::empty());
        return report(State::Done, format!("the player is up to date{}", left.words()));
    }

    let mut to_copy: BTreeSet<(usize, String)> = plan.copies.iter().map(|c| (c.volume, c.rel.clone())).collect();
    save_pending(&env.data, to_copy.iter());
    if !plan.copies.is_empty() {
        let n = plan.copies.len();
        log(&format!("copying {n} file{} ({})", crate::plural(n), space::human(bytes)));
    }
    let failures = std::cell::Cell::new(0);
    // Off the charger in the middle of a Wi-Fi copy: stop after the file in hand.
    let off_charge = || over_wifi.is_some_and(|a| charging(a) != Some(Some(true)));
    let unplugged = || {
        volumes
            .iter()
            .enumerate()
            .any(|(role, v)| !marker(&stats::drive_root(&v.root)).is_some_and(|(id, r)| id == p.id && r == role))
    };
    let out = apply::apply(
        &plan,
        library,
        &volumes,
        &mut manifests,
        |c| analysis.blob(&c.tag).ok(),
        false,
        || failures.get() >= FAILURES_IN_A_ROW || env.data.join(STOP).exists() || unplugged() || off_charge(),
        |ev| match ev {
            apply::Event::Copied { rel, volume, .. } => {
                failures.set(0);
                to_copy.remove(&(*volume, rel.clone()));
                log(&format!("copied {rel}"));
            }
            apply::Event::Failed { what, error } => {
                failures.set(failures.get() + 1);
                log(&format!("FAILED {what}: {error}"));
            }
            apply::Event::Playlist { name, tracks, .. } => {
                log(&format!("playlist {name} ({tracks} track{})", crate::plural(*tracks)))
            }
            apply::Event::Removed { rel, .. } => log(&format!("cleared a half-written file: {rel}")),
        },
    );
    match out {
        // Only now are the copies in the player's manifests; after an error they all stay ours.
        Ok(o) => {
            save_pending(&env.data, to_copy.iter());
            if o.failed > 0 || o.stopped {
                report(
                    State::Later,
                    format!(
                        "copied {} file{}, {} still to go{}; it tries again",
                        o.copied,
                        crate::plural(o.copied),
                        to_copy.len(),
                        if o.failed > 0 { format!(" ({} did not arrive)", o.failed) } else { String::new() }
                    ),
                )
            } else {
                let s = crate::plural(o.copied);
                report(State::Done, format!("copied {} file{s} ({}){}", o.copied, space::human(o.bytes), left.words()))
            }
        }
        // Pulled out part way, the manifest has nowhere to go: say what happened, not the error.
        Err(_) if unplugged() => {
            report(State::Later, "the player was disconnected part way; it carries on when it is back")
        }
        Err(e) => report(State::Later, format!("stopped: {e}; it tries again")),
    }
}

// ── The log and the status ───────────────────────────────────────────────────────────────────────

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// `2026-12-24 18:05:09`, this PC's time.
pub fn time_words(utc: i64) -> String {
    let t = utc + crate::localtime::utc_offset_at(utc);
    let (y, m, d) = crate::localtime::civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y}-{m:02}-{d:02} {:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

/// A line of `watch.log`. Give it nothing with the share's code in it ([`pass`] does not).
pub fn log(data: &Path, line: &str) {
    let path = data.join(LOG);
    if fs::metadata(&path).is_ok_and(|m| m.len() > LOG_BYTES) {
        let _ = fs::rename(&path, path.with_extension("log.old"));
    }
    let _ = OpenOptions::new()
        .append(true)
        .create(true)
        .open(&path)
        .and_then(|mut f| writeln!(f, "{} {line}", time_words(now_secs())));
}

/// The last thing that happened: (state, when, message). For `status` and the window.
pub fn status(data: &Path) -> Option<(State, i64, String)> {
    let text = fs::read_to_string(data.join(STATUS)).ok()?;
    let value = |k: &str| text.lines().find_map(|l| l.strip_prefix(k));
    let state = match value("state=")? {
        "done" => State::Done,
        "held" => State::Held,
        _ => State::Later,
    };
    Some((state, value("time=")?.parse().ok()?, value("message=")?.to_string()))
}

/// Write `r` to the status file and the log, when it says something new.
pub fn note(data: &Path, r: &Report) {
    let message = r.message.replace(['\n', '\r'], " ");
    let state = r.state.word();
    if status(data).is_some_and(|(s, _, m)| s.word() == state && m == message) {
        return;
    }
    let _ = cache::write_atomic(
        &data.join(STATUS),
        format!("state={state}\ntime={}\nmessage={message}\n", now_secs()).as_bytes(),
    );
    log(data, &message);
}

// ── Staying running ──────────────────────────────────────────────────────────────────────────────

/// A number that changes when what would be copied does. `None`: the music folder is not there.
fn fingerprint(env: &Env, c: &Choice) -> Option<u64> {
    let mut h = DefaultHasher::new();
    let source = sync::scan_library(&c.library).ok()?;
    (&c.library, c.sensme, c.extras, &c.playlists).hash(&mut h);
    c.gb.iter().for_each(|g| g.map(f64::to_bits).hash(&mut h));
    source.iter().for_each(|f| (&f.rel, f.size, f.mtime).hash(&mut h));
    if let Some(dir) = &c.playlists {
        let mut lists: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((e.file_name(), cache::stat(&e.path()).ok()?)))
            .collect();
        lists.sort();
        lists.hash(&mut h);
    }
    // New analysis means new tags to copy; a new answer about a shared song, a new plan.
    for f in ["index.tsv", shared::STORE_NAME] {
        cache::stat(&env.cache.join(f)).ok().hash(&mut h);
    }
    Some(h.finish())
}

/// (the music folder's fingerprint, when a copy last ran).
type Key = (u64, u64);

#[derive(Default)]
pub struct Watcher {
    /// What the player was last brought up to date with, and what waits for a click.
    done: Option<Key>,
    held: Option<Key>,
    library: Option<u64>,
    /// The last two looks at the folder agreed: nothing is half-written into it.
    settled: bool,
    cable: bool,
    next_walk: u64,
    next_try: u64,
    wait: u64,
}

impl Watcher {
    pub fn new(data: &Path) -> Watcher {
        let done = fs::read_to_string(data.join(STATE)).ok().and_then(|t| {
            let (a, b) = t.trim().split_once(' ')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        });
        Watcher { done, ..Watcher::default() }
    }

    /// Is there a readable music folder that the player has not been given?
    fn pending(&self, stamp: u64) -> bool {
        self.library.is_some_and(|l| self.done != Some((l, stamp)))
    }

    fn walk(&mut self, env: &Env, choice: &Choice, now: u64, stamp: u64) -> Option<Report> {
        let seen = fingerprint(env, choice);
        self.settled = seen.is_some() && self.library.is_none_or(|l| Some(l) == seen);
        self.library = seen;
        self.next_walk = now + if self.pending(stamp) { WALK_PENDING } else { WALK_IDLE };
        seen.is_none().then(|| report(State::Later, "the music folder is not there; nothing touched"))
    }

    /// One look, `now` seconds after the start. Cheap unless something is to be sent.
    pub fn step(
        &mut self,
        env: &Env,
        p: &Pairing,
        choice: &Choice,
        now: u64,
        log: &mut dyn FnMut(&str),
    ) -> Option<Report> {
        let stamp = lock::stamp(&p.id);
        let walked = now >= self.next_walk;
        if walked {
            if let Some(r) = self.walk(env, choice, now, stamp) {
                return Some(r);
            }
        }
        // Drives are only asked about when there is something for them.
        let cable = self.pending(stamp) && find(p, &cables(env, p)).is_ok();
        let appeared = cable && !self.cable;
        self.cable = cable;
        if appeared {
            (self.held, self.next_try, self.wait) = (None, 0, 0);
            // Music added just before it was plugged in.
            if !walked {
                if let Some(r) = self.walk(env, choice, now, stamp) {
                    return Some(r);
                }
            }
        }
        let key = (self.library.filter(|_| self.settled)?, stamp);
        if self.done == Some(key) || self.held == Some(key) || now < self.next_try {
            return None;
        }
        if !cable && p.wifi.is_none() {
            return Some(report(State::Later, "waiting for the player to be connected"));
        }
        let r = pass(env, p, choice, log);
        // The stamp as it is after the pass, which may have copied.
        let key = (key.0, lock::stamp(&p.id));
        match r.state {
            State::Battery => (self.next_try, self.wait) = (now + ASK_AGAIN, 0),
            // Held, and however much changes, not asked again sooner than that.
            State::Unsaid => (self.held, self.next_try, self.wait) = (Some(key), now + ASK_AGAIN, 0),
            State::Done => {
                (self.done, self.held, self.wait) = (Some(key), None, 0);
                let _ = cache::write_atomic(&env.data.join(STATE), format!("{} {}\n", key.0, key.1).as_bytes());
            }
            State::Held => (self.held, self.wait) = (Some(key), 0),
            State::Later => {
                self.wait = (self.wait * 2).clamp(BACK_OFF.0, BACK_OFF.1);
                self.next_try = now + self.wait;
            }
        }
        Some(r)
    }
}

/// Is a watcher running?
pub fn running(data: &Path) -> bool {
    matches!(lock::exclusive(&data.join(ONLY_ONE)), Ok(None))
}

/// Ask a running watcher to end, after the file it is copying.
pub fn stop(data: &Path) -> io::Result<()> {
    fs::write(data.join(STOP), b"")
}

/// Stay running until [`stop`] or [`forget`]. `setup` is read again at each look, so a change in
/// the window is seen.
pub fn run(env: &Env, setup: &mut dyn FnMut() -> Option<(Pairing, Choice)>) -> Result<(), String> {
    fs::create_dir_all(&env.data).map_err(|e| format!("{}: {e}", env.data.display()))?;
    let _only = lock::exclusive(&env.data.join(ONLY_ONE))
        .map_err(|e| format!("{}: {e}", env.data.display()))?
        .ok_or("the background sync is already running")?;
    let _ = fs::remove_file(env.data.join(STOP));
    log(&env.data, "watching");
    let mut watcher = Watcher::new(&env.data);
    let start = Instant::now();
    while !env.data.join(STOP).exists() {
        let Some((p, choice)) = setup() else { break };
        let step = watcher.step(env, &p, &choice, start.elapsed().as_secs(), &mut |l| log(&env.data, l));
        if let Some(r) = step {
            note(&env.data, &r);
        }
        std::thread::sleep(TICK);
    }
    // A request left lying would stop the next `--once` before its first file.
    let _ = fs::remove_file(env.data.join(STOP));
    log(&env.data, "stopped");
    Ok(())
}

#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
