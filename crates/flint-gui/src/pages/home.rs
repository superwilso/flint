//! Home: what is new for the Walkman, one button, whether it fits, and the list of what would
//! happen.
//!
//! The accent means ONE thing here: bytes that would be written. So it is the next step (one button
//! at a time: `Show what would happen` until there is a plan, `Copy to the player` once there is),
//! the part of a meter this copy would add, and the progress bar while it is being added.

use super::*;
use crate::{Job, VolumeFacts};
use flint_core::plural;

const CARD_PAD: i32 = 16;
/// A drive with something chosen, and an empty slot, which has less to say.
const CARD_H: i32 = 82;
const CARD_EMPTY_H: i32 = 50;
const BIG_H: i32 = 42;

pub(super) fn home(m: &Model, inner: i32, bottom: i32, out: &mut Vec<Widget>) {
    let next = m.next_step();
    let on = |id: Id| live(m, id);
    let button = |id: Id, primary: bool| Kind::Button { primary, enabled: on(id) };

    // ── the answer, in words ───────────────────────────────────────────────────────────────
    let (title, sub) = headline(m);
    out.push(w(Id::None, Rect::new(PAD, 18, inner, 34), Kind::Head, title));
    let y = para(out, PAD, 56, inner, &sub).max(76) + 10;

    // ── the one thing to do ────────────────────────────────────────────────────────────────
    //
    // Until both ends are chosen there is one button: the next of them. After that, look and copy
    // are always both drawn, in the same places, so neither moves out from under the pointer that
    // is about to press it; only the colour moves.
    let no_volume = m.volumes.iter().all(Option::is_none);
    let setup = if m.library.is_none() {
        Some((Id::PickLibrary, "Choose your music folder…"))
    } else if no_volume {
        Some((Id::PickVolume(0), "Choose the Walkman…"))
    } else {
        None
    };
    match setup {
        Some((id, label)) => out.push(w(id, Rect::new(PAD, y, 260, BIG_H), button(id, next == id), label)),
        None => {
            for (id, label, x, width) in
                [(Id::Plan, "Show what would happen", 0, 224), (Id::Apply, "Copy to the player", 236, 200)]
            {
                out.push(w(id, Rect::new(PAD + x, y, width, BIG_H), button(id, next == id), label));
            }
        }
    }
    let mut y = y + BIG_H + 16;

    // ── will it fit ────────────────────────────────────────────────────────────────────────
    for i in 0..2 {
        let chosen = m.volumes[i].is_some();
        let card_h = if chosen { CARD_H } else { CARD_EMPTY_H };
        out.push(w(Id::None, Rect::new(PAD, y, inner, card_h), Kind::Card { filled: chosen }, ""));
        let name = if i == 0 { "Player" } else { "Memory card" };
        out.push(w(Id::None, Rect::new(PAD + CARD_PAD, y + 15, 110, 20), Kind::Caption, name));
        let id = Id::PickVolume(i);
        // With no drive chosen at all, the big button above is the player's Choose.
        let has_button = !(setup.is_some_and(|(s, _)| s == id));
        const PICK_W: i32 = 96;
        if has_button {
            let label = if chosen { "Change…" } else { "Choose…" };
            out.push(w(id, Rect::new(PAD + inner - 10 - PICK_W, y + 10, PICK_W, BTN_H), button(id, next == id), label));
        }
        let (path, placeholder) = match &m.volumes[i] {
            Some(p) => (p.display().to_string(), false),
            None if i == 0 => ("Not chosen".to_string(), true),
            None => ("Optional: the card in the player".to_string(), true),
        };
        let path_x = PAD + CARD_PAD + 116;
        out.push(w(
            Id::None,
            Rect::new(path_x, y + 15, (PAD + inner - 20 - PICK_W - path_x).max(80), 20),
            Kind::Value { placeholder },
            path,
        ));
        if chosen {
            meter(m, i, y, inner, out);
        }
        y += card_h + 8;
    }

    // ── from where, and with what ──────────────────────────────────────────────────────────
    // On a short window a shown plan needs the room more; Settings is in the rail either way.
    if m.library.is_some() && !(m.planned && bottom < 620) {
        const CHANGE_W: i32 = 96;
        let text = from_line(m);
        let width = inner - CHANGE_W - 14;
        let after = para(out, PAD, y + 8, width, &text);
        out.push(w(
            Id::Tab(Tab::Setup),
            Rect::new(PAD + inner - CHANGE_W, y + 6, CHANGE_W, BTN_H),
            Kind::Tool { enabled: true },
            "Settings",
        ));
        y = after.max(y + 36) + 10;
    }

    // What the player is waiting for this PC to do, once a read has said so.
    if m.player.read {
        let mut todo = Vec::new();
        match m.player.plays.iter().filter(|p| p.kind == "PLAY").count() {
            0 => {}
            1 => todo.push((Id::Tab(Tab::Likes), "1 play to send".to_string())),
            n => todo.push((Id::Tab(Tab::Likes), format!("{} plays to send", thousands(n)))),
        }
        match m.player.playlists.iter().filter(|p| p.edited).count() {
            0 => {}
            1 => todo.push((Id::Tab(Tab::Backup), "1 changed playlist".to_string())),
            n => todo.push((Id::Tab(Tab::Backup), format!("{} changed playlists", thousands(n)))),
        }
        if !todo.is_empty() {
            let (_, last) = flow(out, m, PAD, y, inner, &todo);
            y = last + BTN_H + 10;
        }
    }
    y = crate::auto::home_line(m, y, inner, out);

    // ── what the plan asks of the owner, and the plan itself ───────────────────────────────
    y = ticks(m, y, inner, bottom, out);
    log_pane(
        out,
        &m.log,
        "Every file Flint would copy or remove is listed here before anything is written.",
        (PAD, y, inner, bottom - y),
        m.scroll[Tab::Sync.index()][Area::Log as usize],
    );
}

/// The title of Home and the sentence under it, from what is chosen and what last happened.
fn headline(m: &Model) -> (String, String) {
    let say = |t: &str, s: &str| (t.to_string(), s.to_string());
    if let Some(r) = m.footer_job(Tab::Sync) {
        return if r.job == Job::Apply {
            say("Copying to your Walkman", "Stop lets the file in hand finish first.")
        } else {
            say("Looking for what is new", "Comparing your library with the Walkman. Nothing is being written.")
        };
    }
    if m.library.is_none() {
        return say("Choose your music folder", "Everything in it is copied to the Walkman, album by album.");
    }
    if m.volumes.iter().all(Option::is_none) {
        return say("Connect your Walkman", "Plug it in, turn on USB storage, then choose its drive.");
    }
    if let Some(why) = m.waits_for(Job::Plan) {
        // Grey with every input in place is a question; this is the answer.
        return say("Busy for the moment", &why);
    }
    if m.planned {
        let bytes: u64 = m.dest.iter().flatten().map(|d| d.to_copy).sum();
        let albums: usize = m.dest.iter().flatten().map(|d| d.albums).sum();
        return if bytes == 0 {
            say("Nothing new to copy", "Copy also does the removals listed below, and removes what you tick.")
        } else {
            (
                format!("{} to copy", flint_core::space::human(bytes)),
                format!(
                    "{} album{}. Nothing has been written yet: Copy does exactly what is listed below.",
                    thousands(albums),
                    plural(albums)
                ),
            )
        };
    }
    match &m.last_sync {
        Some((job, true, said)) if *job == Job::Apply => {
            let title = if said.contains("failed") || said.contains("Stopped") {
                "Not everything was copied"
            } else {
                "Copy finished"
            };
            say(title, said)
        }
        Some((_, true, said)) => say("Your Walkman is up to date", said),
        Some((_, false, why)) => say("That did not work", why),
        None => say("Ready to compare", "See what is new for the Walkman. Nothing is written until you press Copy."),
    }
}

/// The capacity bar of drive `i` and the line of figures under it.
fn meter(m: &Model, i: usize, y: i32, inner: i32, out: &mut Vec<Widget>) {
    let facts: VolumeFacts = m.dest[i].unwrap_or_default();
    let known = facts.budget > 0;
    let (have, add) = if known {
        let b = facts.budget as f32;
        let have = (facts.on_device as f32 / b).clamp(0.0, 1.0);
        (have, (facts.to_copy as f32 / b).clamp(0.0, 1.0 - have))
    } else {
        (0.0, 0.0)
    };
    out.push(w(
        Id::None,
        Rect::new(PAD + CARD_PAD, y + 46, inner - CARD_PAD * 2, 10),
        Kind::Meter { have, add, known },
        "",
    ));
    let human = flint_core::space::human;
    let limited = !m.budget[i].trim().is_empty();
    let line = if known {
        let new = if facts.to_copy == 0 {
            "Nothing to copy".to_string()
        } else {
            format!("{} to copy in {} album{}", human(facts.to_copy), thousands(facts.albums), plural(facts.albums))
        };
        let free = facts.budget.saturating_sub(facts.on_device + facts.to_copy);
        format!(
            "{new}, {} already there, {} free of {}{}",
            human(facts.on_device),
            human(free),
            human(facts.budget),
            if limited { " allowed" } else { "" }
        )
    } else if matches!(m.last_sync, Some((Job::Apply, ..))) {
        "Show what would happen to see how full it is now".to_string()
    } else {
        "Not read yet".to_string()
    };
    out.push(w(Id::None, Rect::new(PAD + CARD_PAD, y + 60, inner - CARD_PAD * 2, 18), Kind::Hint, line));
}

/// What a copy takes and what it carries, in a sentence.
fn from_line(m: &Model) -> String {
    let path = |p: &Option<std::path::PathBuf>| p.as_deref().map(short).unwrap_or_default();
    let mut s = format!("Music from {}", path(&m.library));
    if let Some(src) = m.source {
        let size = flint_core::space::human(src.bytes);
        s += &format!(" ({} track{}, {size})", thousands(src.files), flint_core::plural(src.files));
    }
    if m.playlists.is_some() {
        s += &format!(", playlists from {}", path(&m.playlists));
    }
    s += match (m.extras, m.sensme) {
        (true, true) => ". Copies get cover art, lyrics and SensMe tags.",
        (true, false) => ". Cover art and lyrics are copied too.",
        (false, true) => ". Copies get SensMe tags.",
        (false, false) => ". Music only.",
    };
    s
}

/// Two kinds of tick, in one list above the log, each under its own line:
/// * what Flint did not put on the player (audit F1): kept unless ticked;
/// * the same recording on two albums: ticked, it is copied once and listed under both.
///
/// A few lines show, then the list scrolls.
fn ticks(m: &Model, mut y: i32, inner: i32, bottom: i32, out: &mut Vec<Widget>) -> i32 {
    let mut lines: Vec<(Id, String, Option<bool>)> = Vec::new();
    let say = |lines: &mut Vec<(Id, String, Option<bool>)>, text: &str| {
        lines.extend(wrap(text, inner - 20).into_iter().map(|l| (Id::None, l, None)));
    };
    if !m.foreign.is_empty() {
        let two = m.volumes[1].is_some();
        say(&mut lines, "Not put there by Flint. Kept unless ticked; ticked ones go with the copy.");
        for (i, f) in m.foreign.iter().enumerate() {
            let place = if !two {
                ""
            } else if f.volume == 0 {
                ", player"
            } else {
                ", card"
            };
            let what = if f.playlist {
                "playlist".to_string()
            } else if f.files == 1 {
                "1 file".to_string()
            } else {
                format!("{} files", thousands(f.files))
            };
            let ticked = m.also_remove.contains(&(f.volume, f.name.clone()));
            lines.push((Id::ToggleForeign(i), format!("{} ({what}{place})", f.name), Some(ticked)));
        }
    }
    if !m.pairs.is_empty() {
        say(&mut lines, "Same song on two albums. Ticked: copied once. Swap keeps the other file.");
        for (i, (p, yes)) in m.pairs.iter().enumerate() {
            lines.push((Id::TogglePair(i), format!("{}  (same as {})", p.also, p.keep), Some(*yes)));
        }
    }
    if lines.is_empty() {
        return y;
    }
    const ROW: i32 = 24;
    const SWAP_W: i32 = 96;
    let room = ((bottom - y - 80) / ROW).clamp(2, 6) as usize;
    let visible = lines.len().min(room);
    let first = m.scroll[Tab::Sync.index()][Area::Table as usize].min(lines.len() - visible);
    for (k, (id, text, ticked)) in lines.iter().enumerate().skip(first).take(visible) {
        let mut rect = Rect::new(PAD, y + (k - first) as i32 * ROW, inner - 20, 22);
        // A pair's row ends in its Swap.
        if let Id::TogglePair(i) = id {
            let swap = Id::SwapPair(*i);
            out.push(w(
                swap,
                Rect::new(rect.right() - SWAP_W, rect.y, SWAP_W, 22),
                Kind::Button { primary: false, enabled: live(m, swap) },
                "Swap",
            ));
            rect.w -= SWAP_W + 8;
        }
        match ticked {
            Some(on) => out.push(w(*id, rect, Kind::Check { on: *on, enabled: live(m, *id) }, text.clone())),
            None => hint(out, rect.x, rect.y + 3, rect.w, text),
        }
    }
    if lines.len() > visible {
        scrollbar(out, Area::Table, (PAD, y, inner, visible as i32 * ROW), first, visible, lines.len());
    }
    y += visible as i32 * ROW + 10;
    y
}
