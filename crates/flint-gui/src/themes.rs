//! Shared themes and the offline theme editor: Palettes ▸ Themes.
//!
//! The list, the checks and the install live in `flint_core::theme`; this is the page, the two
//! jobs that carry them out, and the editor file (one HTML page the release build may carry).

use crate::job::{Settings, Update};
use crate::pages::BAR_W;
use crate::pages::{cell, heading, hint, scrollbar, w};
use crate::{live, Area, Id, Kind, Model, Rect, Tone, Widget, PAD};
use flint_core::palette::Have;
use flint_core::theme::{self, SharedTheme, DIR_NAME};
use std::sync::atomic::{AtomicBool, Ordering};

/// Palettes ▸ Themes: the shared list as last read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Themes {
    pub open: bool,
    pub items: Vec<SharedTheme>,
    /// The list has been read this session, even if it came back empty.
    pub read: bool,
    /// The one being installed, by index into `items`.
    pub installing: Option<usize>,
}

// ── The editor ───────────────────────────────────────────────────────────────────────────────

#[cfg(has_theme_editor)]
static EDITOR: Option<&[u8]> = Some(include_bytes!("../assets/cinder-theme-editor.html"));
#[cfg(not(has_theme_editor))]
static EDITOR: Option<&[u8]> = None;

/// The editor page this build carries, if it does.
pub fn editor_bytes() -> Option<&'static [u8]> {
    EDITOR
}

/// What "Open the theme editor" opens: the carried file, written to Flint's folder in the temp
/// directory, or the editor's page on the web when this build has none (or the write fails).
pub fn editor_target() -> String {
    let Some(bytes) = EDITOR else { return theme::MAKE_URL.into() };
    let dir = std::env::temp_dir().join("flint");
    let file = dir.join("cinder-theme-editor.html");
    match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&file, bytes)) {
        Ok(()) => file.display().to_string(),
        Err(_) => theme::MAKE_URL.into(),
    }
}

/// Hand a URL or a file to the system's default program (the command line's way; the window uses
/// its own `open_url`).
pub fn open(target: &str) {
    use std::process::{Command, Stdio};
    let mut c = if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" })
    };
    let _ = c.arg(target).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

// ── The jobs ─────────────────────────────────────────────────────────────────────────────────

pub(crate) fn fetch_job(s: &Settings, cancel: &AtomicBool, emit: &mut dyn FnMut(Update)) -> Result<String, String> {
    emit(Update::Say("reading the list of shared themes".into()));
    let root = s.internal.as_ref().map(|v| v.join(DIR_NAME));
    let items = theme::read_shared(root.as_deref(), &mut |i, n| {
        emit(Update::Progress(Some(i as f32 / n.max(1) as f32)));
        !cancel.load(Ordering::Relaxed)
    })?;
    emit(Update::Progress(None));
    let n = items.len();
    emit(Update::Themes(items));
    Ok(match n {
        0 => "No shared themes yet".into(),
        1 => "1 shared theme".into(),
        n => format!("{n} shared themes"),
    })
}

pub(crate) fn install_job(s: &Settings, emit: &mut dyn FnMut(Update)) -> Result<String, String> {
    let player = s.internal.as_ref().filter(|r| r.is_dir());
    let root = player.ok_or("choose the player's internal memory on the Sync page")?.join(DIR_NAME);
    let (id, files) = s.theme_install.as_ref().ok_or("there is no theme to install")?;
    theme::check(id, files)?;
    std::fs::create_dir_all(&root).map_err(|e| format!("{}: {e}", root.display()))?;
    let o = theme::install_shared(&root, id, files)?;
    let have = if o == theme::Outcome::Installed { Have::Same } else { Have::Different };
    emit(Update::ThemeHave(id.clone(), have));
    Ok(theme::say(id, o))
}

// ── The page ─────────────────────────────────────────────────────────────────────────────────

/// Would Install do anything for theme `i`? Never over a folder the person has.
pub fn installable(m: &Model, i: usize) -> bool {
    m.themes.items.get(i).is_some_and(|t| t.have == Have::Absent) && m.volumes[0].is_some()
}

pub(crate) fn view(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    heading(out, PAD, y + 6, "Shared themes");
    let mut rx = PAD + inner;
    for (id, label, bw) in [
        (Id::CloseThemes, "Close", 80),
        (Id::ThemeEditor, "Open the theme editor", 210),
        (Id::BrowseThemes, "See them on the site", 190),
        (Id::FetchThemes, "Refresh", 96),
    ] {
        rx -= bw;
        out.push(w(id, Rect::new(rx, y, bw, 30), Kind::Tool { enabled: live(m, id) }, label));
        rx -= 10;
    }
    y += 42;
    let items = &m.themes.items;
    let note = if !m.themes.read {
        if m.is_running(crate::Job::FetchThemes) {
            "Reading the list…"
        } else {
            "Refresh reads the list of shared themes."
        }
    } else if items.is_empty() {
        "No shared themes yet. See the site for how to share one."
    } else if m.volumes[0].is_none() {
        "Choose the player's internal memory on the Sync page to install."
    } else {
        "Install puts the theme on the player; pick it there in Settings."
    };
    hint(out, PAD, y, inner, note);
    y += 30;
    if items.is_empty() {
        return;
    }
    const ROW_H: i32 = 36;
    const ACT_W: i32 = 150;
    let visible = ((bottom - (y + 36)) / ROW_H).max(0) as usize;
    let scrolls = items.len() > visible && visible > 0;
    let first = m.scrolled(Area::Table).min(items.len().saturating_sub(visible));
    let bar_w = if scrolls { BAR_W + 6 } else { 0 };
    out.push(w(Id::None, Rect::new(PAD, y, inner, 30), Kind::Card { filled: true }, ""));
    out.push(w(Id::None, Rect::new(PAD + 12, y + 6, 200, 18), Kind::Label, "Theme"));
    out.push(w(Id::None, Rect::new(PAD + 232, y + 6, 200, 18), Kind::Label, "Id"));
    let act_x = PAD + inner - bar_w - ACT_W - 8;
    let mut ry = y + 36;
    for (i, t) in items.iter().enumerate().skip(first).take(visible) {
        out.push(w(Id::None, Rect::new(PAD, ry - 2, inner - bar_w, 1), Kind::Rule, ""));
        out.push(w(Id::None, Rect::new(PAD + 12, ry + 8, 210, 20), cell(Tone::Plain, true, false), t.name.clone()));
        out.push(w(Id::None, Rect::new(PAD + 232, ry + 8, 200, 20), cell(Tone::Dim, false, true), t.id.clone()));
        let installing = m.themes.installing == Some(i);
        if live(m, Id::InstallTheme(i)) || installing {
            let label = if installing { "Installing…" } else { "Install" };
            let id = Id::InstallTheme(i);
            out.push(w(id, Rect::new(act_x, ry + 3, ACT_W, 28), Kind::Tool { enabled: live(m, id) }, label));
        } else {
            let (word, tone) = match t.have {
                Have::Same => ("Installed", Tone::Ok),
                Have::Different => ("Yours differs", Tone::Caution),
                Have::Absent => ("", Tone::Dim),
            };
            out.push(w(Id::None, Rect::new(act_x + 8, ry + 8, ACT_W - 8, 20), cell(tone, false, false), word));
        }
        ry += ROW_H;
    }
    if scrolls {
        scrollbar(out, Area::Table, (PAD, y + 34, inner, visible as i32 * ROW_H), first, visible, items.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(has_theme_editor)]
    #[test]
    fn the_carried_editor_is_the_file_it_was_built_from() {
        let file = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/cinder-theme-editor.html")).unwrap();
        assert_eq!(editor_bytes().unwrap(), &file[..]);
        let written = editor_target();
        assert_eq!(std::fs::read(&written).unwrap(), file);
    }

    #[cfg(not(has_theme_editor))]
    #[test]
    fn without_the_editor_the_web_page_opens() {
        assert!(editor_bytes().is_none());
        assert_eq!(editor_target(), theme::MAKE_URL);
    }

    #[test]
    fn the_page_lists_a_theme_and_an_empty_list_says_so() {
        let mut m = Model::new();
        m.themes.open = true;
        m.themes.read = true;
        let texts = |m: &Model| {
            let mut out = Vec::new();
            view(m, 700, 100, 500, &mut out);
            out
        };
        let t = texts(&m);
        assert!(t.iter().any(|w| w.text.starts_with("No shared themes yet")));
        assert!(t.iter().any(|w| w.id == Id::BrowseThemes) && t.iter().any(|w| w.id == Id::ThemeEditor));
        m.volumes[0] = Some("/p".into());
        m.themes.items = vec![SharedTheme { id: "moss".into(), name: "Moss".into(), ..Default::default() }];
        assert!(live(&m, Id::InstallTheme(0)));
        assert!(texts(&m).iter().any(|w| w.id == Id::InstallTheme(0)));
        m.themes.items[0].have = Have::Different;
        assert!(!live(&m, Id::InstallTheme(0)));
        assert!(texts(&m).iter().any(|w| w.text == "Yours differs"));
    }

    /// At the narrowest window no two buttons on the Palettes page, or the Themes page, overlap.
    #[test]
    fn the_buttons_fit_at_the_narrowest_window() {
        let mut m = Model::new();
        m.tab = crate::Tab::Palettes;
        m.palette_dir = Some("/p".into());
        for open in [false, true] {
            m.themes.open = open;
            m.themes.read = true;
            m.themes.items = vec![SharedTheme { id: "moss".into(), name: "Moss".into(), ..Default::default() }];
            let tools: Vec<Rect> = crate::layout(&m, crate::MIN_W, 700)
                .into_iter()
                .filter(|w| matches!(w.kind, Kind::Tool { .. }) && w.rect.y > 60)
                .map(|w| w.rect)
                .collect();
            for (i, a) in tools.iter().enumerate() {
                assert!(a.x + a.w <= crate::MIN_W - PAD + 1, "{a:?} runs off the window");
                for b in &tools[i + 1..] {
                    let apart = a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y;
                    assert!(apart, "{a:?} overlaps {b:?} (themes open: {open})");
                }
            }
        }
    }

    #[test]
    fn opening_reads_the_list_and_install_runs_once() {
        use crate::job::Update;
        let mut m = Model::new();
        m.volumes[0] = Some("/p".into());
        assert_eq!(crate::click(&mut m, Id::OpenThemes), Some(crate::Job::FetchThemes));
        crate::started(&mut m, crate::Job::FetchThemes);
        let one = SharedTheme { id: "moss".into(), name: "Moss".into(), ..Default::default() };
        crate::update(&mut m, crate::Job::FetchThemes, Update::Themes(vec![one]));
        crate::finished(&mut m, crate::Job::FetchThemes, Ok("1 shared theme".into()));
        assert_eq!(crate::click(&mut m, Id::InstallTheme(0)), Some(crate::Job::InstallTheme));
        crate::started(&mut m, crate::Job::InstallTheme);
        assert!(!live(&m, Id::InstallTheme(0)), "one install at a time");
        crate::update(&mut m, crate::Job::InstallTheme, Update::ThemeHave("moss".into(), Have::Same));
        crate::finished(&mut m, crate::Job::InstallTheme, Ok("installed".into()));
        assert_eq!(m.themes.installing, None);
        assert!(!live(&m, Id::InstallTheme(0)), "installed: nothing to do");
        assert_eq!(crate::url_for(&m, Id::BrowseThemes).as_deref(), Some(theme::SITE));
    }
}
