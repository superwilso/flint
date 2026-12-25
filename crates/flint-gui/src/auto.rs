//! "Sync by itself when the player is plugged in": the switch and its line. The work is done by
//! `flint_core::watch`, in a Flint of its own that needs no window.

use std::path::Path;

use flint_core::{autostart, sync, watch};

use crate::job::Settings;
use crate::pages::{row, w};
use crate::{Id, Kind, Model, Rect, Widget, PAD};

/// What the background sync says about itself.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Auto {
    pub on: bool,
    /// Its last word: "copied 12 files (340 MB), 2026-12-24 18:04:11".
    pub status: String,
}

/// How it stands now, from Flint's data folder.
pub fn read(data: &Path) -> Auto {
    let on = watch::load(data).is_some();
    let status = if !on {
        "New music over USB (Wi-Fi needs a later Cinder). Removes nothing.".into()
    } else if !watch::running(data) {
        "Not running. It starts when you sign in, or untick and tick this.".into()
    } else {
        watch::status(data)
            .map_or_else(|| "Waiting for the player.".into(), |(_, at, m)| format!("{m}, {}", watch::time_words(at)))
    };
    Auto { on, status }
}

/// Turn it on for the player that is connected (`s.auto_on`), or off. `start` starts the watcher.
pub fn run(s: &Settings, start: &dyn Fn() -> Result<(), String>) -> Result<String, String> {
    let data = &s.cache;
    if !s.auto_on {
        let env = watch::Env {
            data: data.clone(),
            cache: data.clone(),
            drives: &watch::local_drives,
            shares: &sync::player_shares,
            network: &watch::over_network,
        };
        watch::forget(&env);
        return Ok("Syncing by itself is off.".into());
    }
    // The folders and switches stay the window's: the watcher reads them as they change.
    let wifi = Some(s.player_address.trim().to_string()).filter(|a| watch::split_address(a).is_some());
    watch::pair(data, watch::Pairing { volumes: s.volumes.clone(), wifi, ..Default::default() })?;
    if !watch::running(data) {
        start()?;
    }
    Ok("Flint now copies new music by itself. The first copy to a player is yours to press.".into())
}

/// [`run`]'s `start` and the sign-in start, for the real window.
pub fn job(s: &Settings) -> Result<String, String> {
    let done = run(s, &|| {
        use std::process::{Command, Stdio};
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let quiet = |c: &mut Command| c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
        quiet(Command::new(exe).arg("watch")).map_err(|e| format!("the background sync did not start: {e}"))?;
        // It takes its lock a moment after it starts. Asked before that, the line under the box says
        // "Not running". No polling: asking takes the lock, and the new one would find it taken.
        std::thread::sleep(std::time::Duration::from_millis(500));
        Ok(())
    })?;
    autostart::set(s.auto_on)?;
    Ok(done)
}

/// Home's line about it. Returns where the next thing goes.
pub(crate) fn home_line(m: &Model, y: i32, inner: i32, out: &mut Vec<Widget>) -> i32 {
    let Some(a) = m.auto.as_ref().filter(|a| a.on) else { return y };
    let text = format!("Syncing by itself: {}", a.status);
    out.push(w(Id::None, Rect::new(PAD, y, inner, 18), Kind::Hint, text));
    y + 26
}

/// Its row under Settings ▸ Folders and drives.
pub(crate) fn settings_group(m: &Model, y: i32, inner: i32, out: &mut Vec<Widget>) -> i32 {
    let Some(a) = &m.auto else { return y };
    let y = row(out, y, inner, "Sync by itself", &a.status, 200);
    out.push(w(
        Id::ToggleAuto,
        Rect::new(PAD + inner - 190, y - 38, 190, 22),
        Kind::Check { on: a.on, enabled: crate::live(m, Id::ToggleAuto) },
        "When plugged in",
    ));
    y
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// On marks the connected player and starts one watcher; off takes the mark away. Without a
    /// player it says so and starts nothing.
    #[test]
    fn the_switch_pairs_and_unpairs_the_connected_player() {
        let base = std::env::temp_dir().join(format!("flint-auto-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (data, player) = (base.join("data"), base.join("player"));
        std::fs::create_dir_all(&data).unwrap();
        let mut s = Settings::new(base.join("music"));
        (s.cache, s.volumes, s.auto_on) = (data.clone(), vec![player.clone()], true);
        let started = Cell::new(0);
        let start = || {
            started.set(started.get() + 1);
            Ok(())
        };
        assert!(run(&s, &start).unwrap_err().contains("connect the player first"));
        assert_eq!((started.get(), read(&data).on), (0, false));

        std::fs::create_dir_all(&player).unwrap();
        run(&s, &start).unwrap();
        assert_eq!(started.get(), 1);
        assert!(read(&data).on && read(&data).status.starts_with("Not running"));
        assert!(player.join(watch::MARKER).exists());

        s.auto_on = false;
        run(&s, &start).unwrap();
        assert_eq!((started.get(), read(&data).on), (1, false));
        assert!(!player.join(watch::MARKER).exists());
        std::fs::remove_dir_all(&base).unwrap();
    }
}
