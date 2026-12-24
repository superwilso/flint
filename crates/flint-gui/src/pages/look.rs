//! Look ▸ Palettes: the folder's colour schemes, the shared ones, and making one. Themes are in
//! `themes.rs`.

use super::*;
use flint_core::palette::State;

/// The x of a value beside its label.
const VALUE_X: i32 = PAD + 110;

/// Where a palette stands, in words. The core's own word is the command line's table heading.
fn state_word(state: State) -> &'static str {
    match state {
        State::BuiltIn => "Built in",
        State::New => "New",
        State::Changed => "Changed",
        State::On => "On the player",
        State::PlayerOnly => "Only on the player",
        State::Refused => "Refused",
    }
}

// ── Palettes ───────────────────────────────────────────────────────────────────────────────────

pub(super) fn palettes(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    use flint_core::palette::to_send;
    if m.draft.open {
        palette_editor(m, inner, y, bottom, out);
        return;
    }
    if m.shop.open {
        shop(m, inner, y, bottom, out);
        return;
    }
    y = para(
        out,
        PAD,
        y,
        inner,
        "Colour schemes for Cinder. Each is checked with the player's own readability rules before it is sent.",
    ) + 8;

    // The folder on this PC.
    out.push(w(Id::None, Rect::new(PAD, y + 7, 104, 20), Kind::Label, "On this PC"));
    let (text, ph) = match &m.palette_dir {
        Some(p) => (p.display().to_string(), false),
        None => ("No folder chosen".to_string(), true),
    };
    let choose = tool_w("Choose…");
    let value_w = inner - (VALUE_X - PAD) - choose - 14;
    out.push(w(Id::None, Rect::new(VALUE_X, y + 6, value_w, 22), Kind::Value { placeholder: ph }, text));
    flow(out, m, PAD + inner - choose, y, inner, &[(Id::PickPalettes, "Choose…".into())]);
    y += 46;

    // Check, then Send: Send writes a few small files into cinder_palettes, never music, so it
    // stays quiet. The accent stays with the music copy.
    let n = to_send(&m.palette_rows).len();
    let send = match n {
        0 => "Send to the player".to_string(),
        1 => "Send 1 to the player".to_string(),
        n => format!("Send {n} to the player"),
    };
    let new = if m.draft.hex[0].is_empty() { "New palette" } else { "Your palette" };
    flow(
        out,
        m,
        PAD,
        y,
        inner,
        &[
            (Id::CheckPalettes, "Check".into()),
            (Id::SendPalettes, send),
            (Id::NewPalette, new.into()),
            (Id::OpenShop, "Shared palettes".into()),
        ],
    );
    y += 40;
    let waits = m.waits_for(crate::Job::CheckPalettes);
    let note = if let Some(why) = waits.as_deref() {
        why
    } else if m.palette_dir.is_none() {
        "Choose a folder to check, install shared palettes into and save new ones in."
    } else if m.volumes[0].is_none() {
        "Choose the player on Home to compare and send."
    } else if m.palette_rows.is_empty() {
        "Check compares this folder with what the player holds. It writes nothing."
    } else {
        ""
    };
    hint(out, PAD, y, inner, note);
    y += 28;
    if m.palette_rows.is_empty() {
        return;
    }

    // The table: name, colours, state, why.
    const ROW_H: i32 = 30;
    let cols = [("Palette", 170), ("Colours", 120), ("On the player", 150)];
    let visible = ((bottom - (y + 36)) / ROW_H).max(0) as usize;
    let scrolls = m.palette_rows.len() > visible && visible > 0;
    let first = m.scrolled(Area::Table).min(m.palette_rows.len().saturating_sub(visible));
    let bar_w = if scrolls { BAR_W + 6 } else { 0 };
    let why_w = inner - bar_w - cols.iter().map(|c| c.1).sum::<i32>();
    let mut cx = PAD + 12;
    for (title, cw) in cols.iter().chain(std::iter::once(&("", why_w))) {
        out.push(w(Id::None, Rect::new(cx, y + 6, cw - 12, 18), Kind::Label, *title));
        cx += cw;
    }
    let mut ry = y + 36;
    for r in m.palette_rows.iter().skip(first).take(visible) {
        out.push(w(Id::None, Rect::new(PAD, ry - 2, inner - bar_w, 1), Kind::Rule, ""));
        let mut cx = PAD + 12;
        out.push(w(
            Id::None,
            Rect::new(cx, ry + 5, cols[0].1 - 16, 20),
            cell(Tone::Plain, true, false),
            r.name.clone(),
        ));
        cx += cols[0].1;
        if let Some(cells) = r.cells {
            out.push(w(Id::None, Rect::new(cx, ry + 6, 100, 16), Kind::Swatch(cells), ""));
        }
        cx += cols[1].1;
        let tone = match r.state {
            State::Refused => Tone::Warn,
            State::New | State::Changed => Tone::Plain,
            State::On | State::BuiltIn => Tone::Ok,
            State::PlayerOnly => Tone::Dim,
        };
        out.push(w(Id::None, Rect::new(cx, ry + 5, cols[2].1 - 16, 20), cell(tone, false, false), state_word(r.state)));
        cx += cols[2].1;
        let why = if r.why.is_empty() { r.file.clone() } else { in_words(&r.why) };
        let wt = if r.why.is_empty() { Tone::Dim } else { Tone::Warn };
        out.push(w(Id::None, Rect::new(cx, ry + 5, (why_w - 16).max(10), 20), cell(wt, false, false), why));
        ry += ROW_H;
    }
    if scrolls {
        scrollbar(out, Area::Table, (PAD, y + 34, inner, visible as i32 * ROW_H), first, visible, m.palette_rows.len());
    }
}

/// Palettes ▸ Shared palettes: everything in the shared repository, searchable, each with its day
/// and night colours as the player draws them and one button that installs it.
fn shop(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    use flint_core::palette::Have;
    heading(out, PAD, y + 4, "Shared palettes");
    let mut rx = PAD + inner;
    for (id, label) in [
        (Id::CloseShop, "Close"),
        (Id::BrowsePalettes, "Open on GitHub"),
        (Id::FetchPalettes, "Get all"),
        (Id::FetchShop, "Refresh"),
    ] {
        let bw = tool_w(label);
        rx -= bw;
        flow(out, m, rx, y, inner, &[(id, label.into())]);
        rx -= 10;
    }
    y += 42;

    const SEARCH_W: i32 = 300;
    field(out, m, Field::ShopSearch, Rect::new(PAD, y, SEARCH_W, 30));
    let shown = m.shop.shown();
    let total = m.shop.items.len();
    let note = if !m.shop.read {
        if m.is_running(crate::Job::FetchShop) {
            "Reading the list…".to_string()
        } else {
            "Refresh reads the list from github.com/superwilso/cinder-themes.".to_string()
        }
    } else if total == 0 {
        "Nobody has shared a palette yet.".to_string()
    } else if shown.is_empty() {
        "Nothing matches. Try light, dark, or part of a name.".to_string()
    } else if m.palette_dir.is_none() {
        format!("{} of {total}. Choose a folder above to install into.", shown.len())
    } else if m.volumes[0].is_none() {
        format!("{} of {total}. Install puts it in your folder; Send takes it to the player.", shown.len())
    } else {
        format!("{} of {total}. Install puts it in your folder and on the player.", shown.len())
    };
    hint(out, PAD + SEARCH_W + 14, y + 6, inner - SEARCH_W - 14, &note);
    y += 44;
    if shown.is_empty() {
        return;
    }

    // Palette, by day, by night, what it is, and Install or where it already is.
    const ROW_H: i32 = 36;
    const ACT_W: i32 = 112;
    let cols = [("Palette", 160), ("By day", 112), ("By night", 112), ("Kind", 140)];
    let visible = ((bottom - (y + 36)) / ROW_H).max(0) as usize;
    let scrolls = shown.len() > visible && visible > 0;
    let first = m.scrolled(Area::Table).min(shown.len().saturating_sub(visible));
    let bar_w = if scrolls { BAR_W + 6 } else { 0 };
    let mut cx = PAD + 12;
    for (title, cw) in cols {
        out.push(w(Id::None, Rect::new(cx, y + 6, cw - 12, 18), Kind::Label, title));
        cx += cw;
    }
    let act_x = PAD + inner - bar_w - ACT_W - 8;
    let mut ry = y + 36;
    for &i in shown.iter().skip(first).take(visible) {
        let p = &m.shop.items[i];
        out.push(w(Id::None, Rect::new(PAD, ry - 2, inner - bar_w, 1), Kind::Rule, ""));
        let mut cx = PAD + 12;
        out.push(w(
            Id::None,
            Rect::new(cx, ry + 8, cols[0].1 - 16, 20),
            cell(Tone::Plain, true, false),
            p.name.clone(),
        ));
        cx += cols[0].1;
        if p.loads() {
            for cells in [p.day, p.night] {
                out.push(w(Id::None, Rect::new(cx, ry + 9, 100, 16), Kind::Swatch(cells), ""));
                cx += 112;
            }
            let kind = format!(
                "{}, {}",
                if p.light { "Light" } else { "Dark" },
                if p.own_accent { "own accent" } else { "any accent" }
            );
            out.push(w(Id::None, Rect::new(cx, ry + 8, cols[3].1 - 12, 20), cell(Tone::Dim, false, false), kind));
        } else {
            let why = format!("Cinder would refuse it: {}", in_words(&p.why));
            out.push(w(Id::None, Rect::new(cx, ry + 8, act_x - cx - 8, 20), cell(Tone::Warn, false, false), why));
        }
        // The button while there is something to do; otherwise where it already is.
        let installing = m.shop.installing == Some(i);
        if live(m, Id::InstallShared(i)) || installing {
            let label = if installing {
                "Installing…"
            } else if m.volumes[0].is_some() {
                "Install"
            } else {
                "Get"
            };
            out.push(w(
                Id::InstallShared(i),
                Rect::new(act_x, ry + 3, ACT_W, 28),
                Kind::Tool { enabled: live(m, Id::InstallShared(i)) },
                label,
            ));
        } else if p.loads() {
            let (word, tone) = match (p.folder, p.player) {
                (Have::Different, _) | (_, Have::Different) => ("Yours differs", Tone::Caution),
                (_, Have::Same) => ("Installed", Tone::Ok),
                (Have::Same, _) => ("In your folder", Tone::Ok),
                _ => ("", Tone::Dim),
            };
            out.push(w(Id::None, Rect::new(act_x + 8, ry + 8, ACT_W - 8, 20), cell(tone, false, false), word));
        }
        ry += ROW_H;
    }
    if scrolls {
        scrollbar(out, Area::Table, (PAD, y + 34, inner, visible as i32 * ROW_H), first, visible, shown.len());
    }
}

/// A problem as the player words it, with its keys named the way the editor labels them:
/// `day.dim on day.bg` → `Day dim text on Day background`.
fn in_words(problem: &str) -> String {
    const WORDS: [(&str, &str); 9] = [
        ("accent_ink", "text on the accent"),
        ("row_select", "selected row"),
        ("accent", "accent"),
        ("bg", "background"),
        ("panel", "panel"),
        ("line", "lines"),
        ("ink", "text"),
        ("dim", "dim text"),
        ("faint", "faint text"),
    ];
    let mut out = String::new();
    let mut rest = problem;
    while let Some(i) = rest.find("day.").into_iter().chain(rest.find("night.")).min() {
        out.push_str(&rest[..i]);
        let (mode, tail) =
            if rest[i..].starts_with("day.") { ("Day", &rest[i + 4..]) } else { ("Night", &rest[i + 6..]) };
        let end = tail.find(|c: char| !(c.is_ascii_lowercase() || c == '_')).unwrap_or(tail.len());
        match WORDS.iter().find(|(k, _)| *k == &tail[..end]) {
            Some((_, word)) => {
                out.push_str(&format!("{mode} {word}"));
                rest = &tail[end..];
            }
            None => {
                out.push_str(&rest[i..i + mode.len() + 1]);
                rest = &rest[i + mode.len() + 1..];
            }
        }
    }
    out.push_str(rest);
    out.replace("`", "")
}

/// Palettes ▸ New palette: a name, twelve colours (eighteen with an accent of its own), a preview
/// as the player would draw it, and the player's own verdict, updated with every key.
fn palette_editor(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    use crate::Draft;
    let d = &m.draft;
    let problems = d.problems();
    heading(out, PAD, y + 4, "New palette");
    let mut rx = PAD + inner;
    for (id, label) in [(Id::ClosePalette, "Close"), (Id::SharePalette, "Share…"), (Id::SavePalette, "Save to folder")]
    {
        let bw = tool_w(label);
        rx -= bw;
        flow(out, m, rx, y, inner, &[(id, label.into())]);
        rx -= 10;
    }
    y += 42;

    const LABEL_W: i32 = 80;
    out.push(w(Id::None, Rect::new(PAD, y + 5, LABEL_W, 20), Kind::Label, "Name"));
    field(out, m, Field::PaletteName, Rect::new(PAD + LABEL_W, y, 180, BTN_H));
    let sx = PAD + LABEL_W + 196;
    out.push(w(Id::None, Rect::new(sx, y + 5, 86, 20), Kind::Label, "Start from"));
    for (i, name) in Draft::STARTS.iter().enumerate() {
        out.push(w(
            Id::PaletteStart(i),
            Rect::new(sx + 90 + i as i32 * 70, y, 70, BTN_H),
            Kind::Segment { on: d.start == i },
            *name,
        ));
    }
    y += 36;
    if let Some(i) = d.confirm_start {
        let name = Draft::STARTS.get(i).copied().unwrap_or("it");
        out.push(w(
            Id::None,
            Rect::new(sx, y, PAD + inner - sx, 18),
            cell(Tone::Caution, false, false),
            format!("This replaces the colours you typed. Click {name} again to go ahead."),
        ));
        y += 22;
    }
    y += 10;

    // The colours: one column per key, day over night.
    // Six colours across, with room left of the margin for the preview.
    let col = ((inner - LABEL_W - 100) / 6).clamp(80, 96);
    let field_w = col - 8;
    let x0 = PAD + LABEL_W;
    let grid = |out: &mut Vec<Widget>, y: i32, heads: &[&str], first: u8| -> i32 {
        for (i, h) in heads.iter().enumerate() {
            hint(out, x0 + i as i32 * col, y, field_w, h);
        }
        let mut y = y + 22;
        for (row, mode) in ["Day", "Night"].iter().enumerate() {
            out.push(w(Id::None, Rect::new(PAD, y + 4, LABEL_W - 8, 20), Kind::Label, *mode));
            for i in 0..heads.len() {
                let f = Field::Colour(first + (row * heads.len() + i) as u8);
                field(out, m, f, Rect::new(x0 + i as i32 * col, y, field_w, 28));
            }
            y += 34;
        }
        y
    };
    let grid_top = y;
    y = grid(out, y, &["Background", "Panel", "Lines", "Text", "Dim text", "Faint text"], 0);
    y += 6;
    out.push(w(
        Id::ToggleOwnAccent,
        Rect::new(PAD, y, 220, 26),
        Kind::Check { on: d.own_accent, enabled: live(m, Id::ToggleOwnAccent) },
        "An accent of its own",
    ));
    let why = if d.own_accent {
        "On: these three are the accent. A light palette needs one."
    } else {
        "Off: the player's six accents are each checked."
    };
    hint(out, PAD + 230, y + 4, x0 + 6 * col - PAD - 230, why);
    y += 34;
    if d.own_accent {
        y = grid(out, y, &["Accent", "Text on it", "Selected row"], 12);
    }

    // The preview, right of the grid: day then night, as the panel draws them (night dimmed).
    let px = x0 + 6 * col + 16;
    let pw = PAD + inner - px;
    if let Some(t) = d.tokens() {
        let mut py = grid_top;
        for (night, label) in [(false, "Day"), (true, "Night")] {
            let sh = t.shown(night, 0);
            hint(out, px, py, pw, label);
            out.push(w(
                Id::None,
                Rect::new(px, py + 20, pw, 22),
                Kind::Swatch([sh.bg, sh.line, sh.dim, sh.ink, sh.acc]),
                "",
            ));
            py += 50;
        }
    }

    // The verdict, in the player's words.
    y += 6;
    if problems.is_empty() {
        let saved = match &m.palette_dir {
            Some(_) => format!("Cinder would load this. Save writes {} into the folder.", d.file()),
            None => format!("Cinder would load this. Choose a folder above to save {} into.", d.file()),
        };
        out.push(w(Id::None, Rect::new(PAD, y, inner, 20), cell(Tone::Ok, false, false), saved));
        return;
    }
    out.push(w(Id::None, Rect::new(PAD, y, inner, 20), cell(Tone::Warn, true, false), "Cinder would refuse it:"));
    y += 22;
    for (i, p) in problems.iter().enumerate() {
        if y + 20 > bottom {
            hint(out, PAD, y - 2, inner, &format!("…and {} more", problems.len() - i));
            break;
        }
        out.push(w(Id::None, Rect::new(PAD + 12, y, inner - 12, 20), cell(Tone::Warn, false, false), in_words(p)));
        y += 20;
    }
}
