//! Every page, and the pieces they are made of.
//!
//! Each page is one question about the library or the player, answered from something Flint already
//! reads: the check store, the manifests, the scrobble log, the likes file, the palette folder.
//! Only Home writes music, so only Home (and the bar of a running job) carries the accent.
//!
//! Same rule as the rest of the window: this is the only place that knows where a page's widgets
//! are, and the paint and the hit test both read it. Pages are laid out as if the window began at
//! the right-hand edge of the rail; [`crate::layout`] moves them there.

mod home;
mod library;
mod log;
mod look;
mod player;
mod settings;

pub use library::VERDICTS;
pub(crate) use log::log_pane;
pub use player::when;

use crate::paint::{elide_start, Face};
use crate::{
    job_of, live, text_w, thousands, Area, Field, Id, Kind, Model, Place, Rect, Tab, Tone, Widget, BTN_H, PAD,
};

pub(crate) fn w(id: Id, rect: Rect, kind: Kind, text: impl Into<String>) -> Widget {
    Widget { id, rect, kind, text: text.into() }
}

pub(crate) fn heading(out: &mut Vec<Widget>, x: i32, y: i32, text: &str) {
    // Segoe UI Semibold runs wider than `text_w` guesses: a quarter more, or "SensMe" is cut.
    let width = text_w(Face::Heading, text) * 5 / 4 + 8;
    out.push(w(Id::None, Rect::new(x, y, width, 22), Kind::Heading, text));
}

pub(crate) fn hint(out: &mut Vec<Widget>, x: i32, y: i32, width: i32, text: &str) {
    out.push(w(Id::None, Rect::new(x, y, width, 18), Kind::Hint, text));
}

pub(crate) fn cell(tone: Tone, strong: bool, mono: bool) -> Kind {
    Kind::Cell { tone, strong, mono }
}

/// `text` broken at its spaces into lines of at most `width`. A single word longer than that is
/// left to be elided.
pub(crate) fn wrap(text: &str, width: i32) -> Vec<String> {
    let max = Face::Small.fits(width).max(1);
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(l) if l.chars().count() + 1 + word.chars().count() <= max => {
                l.push(' ');
                l.push_str(word);
            }
            _ => lines.push(word.to_string()),
        }
    }
    lines
}

/// Quiet prose, on as many lines as it needs. Returns where the next thing goes.
pub(crate) fn para(out: &mut Vec<Widget>, x: i32, mut y: i32, width: i32, text: &str) -> i32 {
    for line in wrap(text, width) {
        hint(out, x, y, width, &line);
        y += 20;
    }
    y
}

/// A settings row: a title, a plain second line under it, and a rule. `control_w` is the room kept
/// at the right for what the caller draws there (at `y + 10`). Returns where the next row goes.
pub(crate) fn row(out: &mut Vec<Widget>, y: i32, inner: i32, title: &str, sub: &str, control_w: i32) -> i32 {
    let text = (inner - control_w - 14).max(40);
    out.push(w(Id::None, Rect::new(PAD, y + 7, text, 20), Kind::Caption, title));
    out.push(w(Id::None, Rect::new(PAD, y + 29, text, 18), Kind::Hint, sub));
    out.push(w(Id::None, Rect::new(PAD, y + 54, inner, 1), Kind::Rule, ""));
    y + 56
}

/// The page on show: its title, its tabs, its body and its status line. `inner` is the width
/// between the margins and `h` the window's height.
pub(crate) fn layout(m: &Model, inner: i32, h: i32, out: &mut Vec<Widget>) {
    let bottom = h - PAD - footer_h(m);
    if m.tab == Tab::Sync {
        home::home(m, inner, bottom, out);
    } else {
        let y = header(m, inner, out);
        match m.tab {
            Tab::Sync => {}
            Tab::Check => library::check(m, inner, y, bottom, out),
            Tab::Moods => library::moods(m, inner, y, bottom, out),
            Tab::SensMe => library::sensme(m, inner, y, bottom, out),
            Tab::Player => player::music(m, inner, y, bottom, out),
            Tab::Likes => player::likes(m, inner, y, bottom, out),
            Tab::Backup => player::backup(m, inner, y, out),
            Tab::Wifi => player::wifi_radio(m, inner, y, bottom, out),
            Tab::Themes => crate::themes::view(m, inner, y, bottom, out),
            Tab::Palettes => look::palettes(m, inner, y, bottom, out),
            Tab::Setup => settings::setup(m, inner, y, out),
            Tab::Settings => settings::accounts(m, inner, y, out),
            Tab::About => settings::about(m, inner, y, out),
        }
    }
    footer(m, inner, h, out);
}

/// The number after a page's name on its tab, when there is one worth showing.
fn tab_count(m: &Model, tab: Tab) -> String {
    match tab {
        Tab::Check if !m.findings.is_empty() => thousands(m.findings.len()),
        Tab::Player if m.player.read => thousands(m.player.albums.len()),
        Tab::Likes if m.player.read => thousands(m.player.plays.len()),
        Tab::Palettes if m.palette_rows.len() > 1 => thousands(m.palette_rows.len() - 1),
        Tab::Palettes if m.player.read && !m.player.palettes.is_empty() => thousands(m.player.palettes.len()),
        _ => String::new(),
    }
}

/// How wide a section tab is: its name, and room for a count on the ones that can have one, so a
/// count arriving never moves a tab.
fn tab_w(t: Tab) -> i32 {
    let counted = matches!(t, Tab::Check | Tab::Player | Tab::Likes | Tab::Palettes);
    text_w(Face::Strong, t.label()) + 24 + if counted { 26 } else { 0 }
}

/// The place's name, its pages as tabs, and on the player's pages the button that reads it.
/// Returns where the body starts.
fn header(m: &Model, inner: i32, out: &mut Vec<Widget>) -> i32 {
    let place = m.tab.place();
    out.push(w(Id::None, Rect::new(PAD, 18, 200, 34), Kind::Head, place.label()));
    if matches!(m.tab, Tab::Player | Tab::Likes | Tab::Backup) {
        out.push(w(
            Id::ReadPlayer,
            Rect::new(PAD + inner - 150, 20, 150, BTN_H),
            Kind::Tool { enabled: live(m, Id::ReadPlayer) },
            "Read the player",
        ));
    }
    if place == Place::Home {
        return 70;
    }
    let mut x = PAD;
    for &t in place.pages() {
        let r = Rect::new(x, 62, tab_w(t), 32);
        out.push(w(Id::Tab(t), r, Kind::Tab { active: m.tab == t, count: tab_count(m, t) }, t.label()));
        x += r.w + 4;
    }
    out.push(w(Id::None, Rect::new(PAD, 97, inner, 1), Kind::Rule, ""));
    112
}

/// Height kept at the bottom of a page for the status line (and the bar, while its job runs).
/// Home says what happened in its headline, the account page beside its buttons.
fn footer_h(m: &Model) -> i32 {
    match m.tab {
        _ if m.footer_job(m.tab).is_some() => 52,
        Tab::Sync | Tab::Settings | Tab::About => 0,
        _ => 28,
    }
}

/// The status line — this page's job's latest word, or what is running elsewhere, or what the
/// last job said — and, while this page's own job runs, its bar and a Stop button.
fn footer(m: &Model, inner: i32, h: i32, out: &mut Vec<Widget>) {
    let job = m.footer_job(m.tab);
    if footer_h(m) == 0 || (m.tab == Tab::Settings) {
        return;
    }
    let mut width = inner;
    if let Some(r) = job {
        const STOP_W: i32 = 90;
        width = inner - STOP_W - 14;
        out.push(w(Id::None, Rect::new(PAD, h - PAD - 38, width, 8), Kind::Progress(r.progress), ""));
        out.push(w(
            Id::Stop,
            Rect::new(PAD + inner - STOP_W, h - PAD - 40, STOP_W, BTN_H),
            Kind::Button { primary: false, enabled: true },
            "Stop",
        ));
    }
    out.push(w(Id::None, Rect::new(PAD, h - PAD - 18, width, 20), Kind::Status, m.status_line(m.tab)));
}

/// A table: a header row, then as many rows as fit above `bottom`, from row `first` (clamped) —
/// with a scrollbar when there are more than fit. `cols` are `(title, width)`; the last column
/// takes what is left. Returns how many rows were drawn.
#[allow(clippy::too_many_arguments)]
fn table<T>(
    out: &mut Vec<Widget>,
    x: i32,
    y: i32,
    width: i32,
    bottom: i32,
    cols: &[(&str, i32)],
    rows: &[T],
    // Asked only for the rows on show: a check can find ten thousand, and this runs on every paint.
    cells: impl Fn(&T) -> Vec<(String, Tone, bool)>,
    first: usize,
) -> usize {
    const ROW_H: i32 = 30;
    let visible = ((bottom - (y + 32)) / ROW_H).max(0) as usize;
    let scrolls = rows.len() > visible && visible > 0;
    let bar_w = if scrolls { BAR_W + 6 } else { 0 };
    let widths: Vec<i32> = cols
        .iter()
        .enumerate()
        .map(
            |(i, (_, cw))| {
                if i + 1 == cols.len() {
                    width - bar_w - cols[..i].iter().map(|c| c.1).sum::<i32>()
                } else {
                    *cw
                }
            },
        )
        .collect();
    let mut cx = x + 4;
    for (i, (title, _)) in cols.iter().enumerate() {
        out.push(w(Id::None, Rect::new(cx, y + 4, widths[i] - 8, 18), Kind::Label, *title));
        cx += widths[i];
    }
    let first = first.min(rows.len().saturating_sub(visible));
    let mut ry = y + 32;
    let mut shown = 0;
    for row in rows.iter().skip(first).take(visible).map(cells) {
        out.push(w(Id::None, Rect::new(x, ry - 4, width - bar_w, 1), Kind::Rule, ""));
        let mut cx = x + 4;
        for (i, (text, tone, strong)) in row.iter().enumerate() {
            let cw = widths.get(i).copied().unwrap_or(80);
            out.push(w(
                Id::None,
                Rect::new(cx, ry + 2, (cw - 12).max(10), 20),
                cell(*tone, *strong, false),
                text.clone(),
            ));
            cx += cw;
        }
        ry += ROW_H;
        shown += 1;
    }
    if scrolls {
        scrollbar(out, Area::Table, (x, y + 30, width, visible as i32 * ROW_H), first, visible, rows.len());
    }
    shown
}

/// A scrollbar's width, inside the right edge of its list.
pub(crate) const BAR_W: i32 = 8;

/// The bar for a list at `(x, y, width, height)`, in its right edge.
pub(crate) fn scrollbar(
    out: &mut Vec<Widget>,
    area: Area,
    list: (i32, i32, i32, i32),
    first: usize,
    visible: usize,
    total: usize,
) {
    let (x, y, width, height) = list;
    out.push(w(
        Id::None,
        Rect::new(x + width - BAR_W - 3, y + 2, BAR_W, (height - 4).max(1)),
        Kind::Scrollbar { area, first, visible, total, list: Rect::new(x, y, width, height) },
        "",
    ));
}

/// A row of equal stat cells: `(number, words under it, tone)`.
fn stats(out: &mut Vec<Widget>, x: i32, y: i32, width: i32, items: &[(String, &str, Tone)]) -> i32 {
    const GAP: i32 = 10;
    const H: i32 = 66;
    let n = items.len().max(1) as i32;
    let cw = (width - GAP * (n - 1)) / n;
    for (i, (num, word, tone)) in items.iter().enumerate() {
        let r = Rect::new(x + i as i32 * (cw + GAP), y, cw, H);
        out.push(w(Id::None, r, Kind::Card { filled: true }, ""));
        out.push(w(Id::None, Rect::new(r.x + 12, r.y + 8, r.w - 24, 28), Kind::Stat { tone: *tone }, num.clone()));
        out.push(w(Id::None, Rect::new(r.x + 12, r.y + 40, r.w - 24, 18), Kind::Label, *word));
    }
    y + H
}

/// How wide a button is for its label.
pub(crate) fn tool_w(label: &str) -> i32 {
    (text_w(Face::Strong, label) + 30).max(96)
}

/// A page's one action, as a button, with a note to its right. The note gives way to the reason the
/// button is grey when something else is holding what it needs.
fn action(out: &mut Vec<Widget>, m: &Model, y: i32, inner: i32, id: Id, label: &str, note: &str) -> i32 {
    let bw = tool_w(label);
    out.push(w(id, Rect::new(PAD, y, bw, BTN_H), Kind::Tool { enabled: live(m, id) }, label));
    let waits = job_of(id).and_then(|j| m.waits_for(j));
    let note = waits.as_deref().unwrap_or(note);
    beside(out, PAD + bw + 14, y, PAD + inner, note).max(y + BTN_H)
}

/// A note beside a row of buttons, centred on it: one line, or two when it needs them.
fn beside(out: &mut Vec<Widget>, x: i32, y: i32, right: i32, note: &str) -> i32 {
    let width = (right - x).max(40);
    let lines = wrap(note, width);
    let top = if lines.len() > 1 { y - 2 } else { y + 8 };
    for (i, line) in lines.iter().enumerate() {
        hint(out, x, top + i as i32 * 18, width, line);
    }
    top + lines.len() as i32 * 18
}

/// Buttons left to right from `x`, each sized to its label, onto a new line when the next would not
/// fit before the right margin. Returns where the next one would go.
fn flow(out: &mut Vec<Widget>, m: &Model, x0: i32, mut y: i32, inner: i32, items: &[(Id, String)]) -> (i32, i32) {
    let mut x = x0;
    for (id, label) in items {
        let bw = tool_w(label);
        if x > x0 && x + bw > PAD + inner {
            (x, y) = (x0, y + BTN_H + 10);
        }
        out.push(w(*id, Rect::new(x, y, bw, BTN_H), Kind::Tool { enabled: live(m, *id) }, label.clone()));
        x += bw + 10;
    }
    (x, y)
}

/// A line of text that takes typing.
fn field(out: &mut Vec<Widget>, m: &Model, f: Field, rect: Rect) {
    out.push(w(
        Id::Field(f),
        rect,
        Kind::Field {
            focused: m.focus == Some(f),
            masked: f.masked(),
            enabled: live(m, Id::Field(f)),
            placeholder: f.placeholder(),
        },
        m.field(f),
    ));
}

/// A path inside a sentence: its end, which says which folder it is.
pub(crate) fn short(p: &std::path::Path) -> String {
    elide_start(&p.display().to_string(), Face::Small, 260)
}

/// What an empty player page offers: the drive, chosen right there.
fn choose_player(out: &mut Vec<Widget>, m: &Model, y: i32, inner: i32, why: &str) {
    let y = para(out, PAD, y, inner, why) + 8;
    flow(out, m, PAD, y, inner, &[(Id::PickVolume(0), "Choose the Walkman…".into())]);
}

#[cfg(test)]
mod heading_tests {
    use super::*;

    /// The window draws headings in Segoe UI Semibold, about 0.6 em a letter.
    #[test]
    fn a_heading_has_room_for_its_words() {
        for text in ["SensMe", "On the Walkman"] {
            let mut out = Vec::new();
            heading(&mut out, 0, 0, text);
            assert!(out[0].rect.w * 10 >= text.len() as i32 * Face::Heading.px() * 6, "{text}");
        }
    }
}
