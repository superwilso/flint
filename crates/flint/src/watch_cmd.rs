//! `flint watch`: the background sync (the engine is `flint_core::watch`).

use std::fs;
use std::path::{Path, PathBuf};

use flint_core::{autostart, cache, sync, watch};

/// What the window remembers, from its `gui.conf`.
fn window() -> flint_gui::Model {
    let mut m = flint_gui::Model::new();
    if let Ok(body) = fs::read_to_string(flint_gui::prefs::path()) {
        flint_gui::prefs::apply(&mut m, &body);
    }
    m
}

fn window_choice() -> watch::Choice {
    let m = window();
    let mut gb: Vec<Option<f64>> = m.budget.iter().map(|g| g.trim().parse().ok()).collect();
    if gb.iter().all(Option::is_none) {
        gb.clear();
    }
    watch::Choice {
        library: m.library.unwrap_or_default(),
        playlists: m.playlists,
        sensme: m.sensme,
        extras: m.extras,
        gb,
    }
}

fn with_env<R>(f: impl FnOnce(&watch::Env) -> R) -> R {
    let data = cache::default_dir();
    f(&watch::Env {
        data: data.clone(),
        cache: data,
        drives: &watch::local_drives,
        shares: &sync::player_shares,
        network: &watch::over_network,
    })
}

/// What `setup` and `status` say about an address.
const ON_WIFI: &str = "by itself only while the player charges, which today's Cinder cannot say: so USB only";

const NOT_SET_UP: &str = "no player is set up for the background sync: flint watch setup";

pub fn run(args: &[String]) -> Result<(), String> {
    let o = super::opts(args)?;
    let pos: Vec<&str> = o.pos.iter().map(String::as_str).collect();
    let data = cache::default_dir();
    match pos.as_slice() {
        [] if o.once => once(),
        [] => with_env(|env| {
            watch::load(&env.data).ok_or(NOT_SET_UP)?;
            watch::run(env, &mut || {
                let p = watch::load(&data)?;
                let choice = p.choice(window_choice());
                Some((p, choice))
            })
        }),
        ["setup", rest @ ..] if rest.len() <= 1 => setup(&o, rest.first().copied()),
        ["status"] => {
            status(&data);
            Ok(())
        }
        ["stop"] => {
            if watch::running(&data) {
                watch::stop(&data).map_err(|e| format!("{}: {e}", data.display()))?;
                println!("asked the background sync to stop; it finishes the file it is on");
            } else {
                println!("the background sync is not running");
            }
            Ok(())
        }
        ["forget"] => {
            if with_env(watch::forget) {
                println!("forgotten: nothing is copied by itself any more");
                if autostart::is_on() {
                    autostart::set(false)?;
                }
            } else {
                println!("no player was set up");
            }
            Ok(())
        }
        ["autostart"] => autostart::show(None),
        ["autostart", "on"] => autostart::show(Some(true)),
        ["autostart", "off"] => autostart::show(Some(false)),
        _ => Err(super::USAGE.into()),
    }
}

fn once() -> Result<(), String> {
    with_env(|env| {
        let p = watch::load(&env.data).ok_or(NOT_SET_UP)?;
        let choice = p.choice(window_choice());
        let report = watch::pass(env, &p, &choice, &mut |line| {
            println!("{line}");
            watch::log(&env.data, line);
        });
        watch::note(&env.data, &report);
        println!("{}", report.message);
        Ok(())
    })
}

/// Absolute, because the watcher is started from somewhere else.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

fn setup(o: &super::Opts, library: Option<&str>) -> Result<(), String> {
    let chosen_in_window = window_choice();
    let library = library.map(|l| absolute(Path::new(l)));
    let wifi = match o.wifi.as_slice() {
        [] => None,
        [one] if watch::split_address(one).is_some() => Some(one.clone()),
        _ => return Err("--wifi takes the one address the player shows: http://…:8081/…".into()),
    };
    let mut volumes: Vec<PathBuf> = o.to.iter().map(|v| absolute(v)).collect();
    if volumes.is_empty() {
        match &wifi {
            Some(address) => volumes = sync::player_shares(address)?,
            None => volumes = window().volumes.into_iter().flatten().collect(),
        }
    }
    if volumes.is_empty() {
        return Err("give the player's drive: --to E:\\ (add a second --to for the card)".into());
    }
    let chosen = library.clone().unwrap_or_else(|| chosen_in_window.library.clone());
    if !chosen.is_dir() {
        return Err("give the music folder: flint watch setup <library folder>".into());
    }
    let pairing = watch::Pairing {
        volumes,
        wifi,
        library,
        playlists: o.playlists.as_deref().map(absolute),
        gb: o.gb.clone(),
        no_sensme: o.no_sensme,
        no_extras: o.no_extras,
        ..watch::Pairing::default()
    };
    let data = cache::default_dir();
    let p = watch::pair(&data, pairing)?;
    println!("set up. Music from {}", chosen.display());
    for v in &p.volumes {
        println!("  to {}", p.redact(&v.display().to_string()));
    }
    if p.wifi.is_some() {
        println!("over Wi-Fi: {ON_WIFI}");
    }
    if p.volumes.iter().all(|v| sync::Manifest::load(&sync::sync_root(v)).records.is_empty()) {
        println!("this player has had no copy from Flint yet: make the first one yourself (Copy, or flint sync)");
    }
    println!("start it with: flint watch   (at every sign-in: flint watch autostart on)");
    Ok(())
}

fn status(data: &Path) {
    println!("background sync: {}", if watch::running(data) { "running" } else { "not running" });
    match watch::load(data) {
        None => println!("{NOT_SET_UP}"),
        Some(p) => {
            for v in &p.volumes {
                println!("  drive  {}", p.redact(&v.display().to_string()));
            }
            if let Some((host, _)) = p.wifi.as_deref().and_then(watch::split_address) {
                println!("  Wi-Fi  {host} ({ON_WIFI})");
            }
            match &p.library {
                Some(l) => println!("  music  {}", l.display()),
                None => println!("  music  the window's folder"),
            }
        }
    }
    if let Some((_, time, message)) = watch::status(data) {
        println!("last: {}  {message}", watch::time_words(time));
    }
    println!("log: {}", data.join(watch::LOG).display());
}
