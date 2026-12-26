//! Widgets → paint commands.
//!
//! This is the whole of the window's appearance, and it is deliberately separate from both
//! backends. A [`Cmd`] is something every 2-D drawing interface has: a filled or outlined
//! rectangle, a run of text, a polyline. GDI draws them with `FillRect`/`RoundRect`/`DrawTextW`,
//! and [`crate::svg`] writes them out as `<rect>`, `<text>` and `<polyline>` — so the SVG preview
//! is not an artist's impression of the window, it is the same command list the window paints.
//!
//! The colours are in [`crate::colors`].

use crate::{layout, Kind, Model, Rect};

pub use crate::colors::{b_of, g_of, r_of, rgb, Theme};

/// Which font a run of text is in. The backend maps these onto real faces; nothing above it names
/// a font, so the SVG and the window agree about which text is big and which is monospaced without
/// agreeing about what is installed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Face {
    /// 22 px semibold — the product name, at the top of the rail.
    Title,
    /// 26 px semibold — the page's title, and on Home the answer itself.
    Head,
    /// 16 px semibold — a section's name.
    Heading,
    /// 22 px semibold — a count.
    Figure,
    /// 15 px — a path. One notch above the body text because it is the content of the window,
    /// not a description of it.
    Path,
    /// 13 px — the captions and the quiet prose.
    Small,
    /// 14 px — everything else.
    Body,
    /// 14 px semibold — a button, a card's name.
    Strong,
    /// 12 px monospaced — the log.
    Mono,
}

impl Face {
    /// Point size at 96 DPI.
    pub fn px(self) -> i32 {
        match self {
            Face::Title | Face::Figure => 22,
            Face::Head => 26,
            Face::Heading => 16,
            Face::Path => 15,
            Face::Small => 13,
            Face::Body => 14,
            Face::Strong => 14,
            Face::Mono => 12,
        }
    }

    pub fn bold(self) -> bool {
        matches!(self, Face::Title | Face::Head | Face::Heading | Face::Strong | Face::Figure)
    }

    pub fn mono(self) -> bool {
        self == Face::Mono
    }

    /// Roughly how wide one character is, used only to decide where to cut a line that does not
    /// fit. It does not have to be right — GDI clips with `DT_END_ELLIPSIS` as well, and the SVG
    /// is a preview — it has to be *close*, so the preview elides in the same place the window
    /// does. Proportional faces average near 0.5 em; Consolas is 0.55 em exactly.
    pub fn advance(self) -> f32 {
        if self.mono() {
            self.px() as f32 * 0.55
        } else {
            self.px() as f32 * 0.52
        }
    }

    pub fn fits(self, width: i32) -> usize {
        (width as f32 / self.advance()).floor().max(0.0) as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    /// Right-aligned, for the figures a meter is read against: numbers line up on their last
    /// digit or they cannot be compared at a glance.
    Right,
}

/// One drawing operation. Everything the window is made of is one of these three.
#[derive(Clone, PartialEq, Debug)]
pub enum Cmd {
    /// A filled and/or outlined rectangle. `radius` > 0 asks for rounded corners.
    Rect { rect: Rect, fill: Option<u32>, border: Option<u32>, radius: i32 },
    /// A run of text, vertically centred in `rect`.
    Text { rect: Rect, text: String, color: u32, face: Face, align: Align },
    /// An open polyline — the tick in a checkbox, and nothing else so far.
    Poly { points: Vec<(i32, i32)>, color: u32, width: i32 },
}

/// Cut `text` down to `width`, keeping the END. Paths are elided from the left because the part
/// that tells you which folder this is lives at the end of one; a path cut from the right elides
/// away exactly the part the user is checking.
pub fn elide_start(text: &str, face: Face, width: i32) -> String {
    let max = face.fits(width);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max || max < 2 {
        return text.to_string();
    }
    let keep = max - 1;
    format!("…{}", chars[chars.len() - keep..].iter().collect::<String>())
}

/// Cut `text` down to `width`, keeping the start. For prose, where the beginning is the meaning.
pub fn elide_end(text: &str, face: Face, width: i32) -> String {
    let max = face.fits(width);
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max || max < 2 {
        return text.to_string();
    }
    format!("{}…", chars[..max - 1].iter().collect::<String>())
}

const CHECK_BOX: i32 = 16;

fn tone_color(t: &Theme, tone: crate::Tone) -> u32 {
    match tone {
        crate::Tone::Plain => t.text,
        crate::Tone::Dim => t.dim,
        crate::Tone::Warn => t.warn,
        crate::Tone::Caution => t.caution,
        crate::Tone::Ok => t.ok,
    }
}

fn fill(rect: Rect, color: u32, radius: i32) -> Cmd {
    Cmd::Rect { rect, fill: Some(color), border: None, radius }
}

/// A line of text from the left, cut at its end when it does not fit.
fn text(rect: Rect, text: &str, color: u32, face: Face) -> Cmd {
    Cmd::Text { rect, text: elide_end(text, face, rect.w), color, face, align: Align::Left }
}

/// Everything the window paints, in back-to-front order.
pub fn commands(m: &Model, w: i32, h: i32, t: &Theme) -> Vec<Cmd> {
    let mut out = vec![Cmd::Rect {
        rect: Rect::new(0, 0, w.max(crate::MIN_W), h.max(crate::MIN_H)),
        fill: Some(t.bg),
        border: None,
        radius: 0,
    }];

    for wid in layout(m, w, h) {
        let r = wid.rect;
        match &wid.kind {
            Kind::Rail => out.push(fill(r, t.rail, 0)),
            Kind::Nav { active } => {
                if *active {
                    out.push(fill(r, t.selected, 8));
                }
                out.push(text(
                    Rect::new(r.x + 12, r.y, r.w - 24, r.h),
                    &wid.text,
                    if *active { t.text } else { t.dim },
                    Face::Heading,
                ));
            }
            Kind::Title => out.push(text(r, &wid.text, t.text, Face::Title)),
            Kind::Head => out.push(text(r, &wid.text, t.text, Face::Head)),
            Kind::Heading => out.push(text(r, &wid.text, t.text, Face::Heading)),
            Kind::Subtitle => out.push(text(r, &wid.text, t.dim, Face::Small)),
            // A card with a volume in it is a filled panel; one without is an outline on the page
            // background. An empty slot should look empty — a panel with a placeholder in it reads
            // as something that failed to load.
            Kind::Card { filled } => out.push(Cmd::Rect {
                rect: r,
                fill: Some(if *filled { t.panel } else { t.bg }),
                border: (!*filled).then_some(t.border),
                radius: 10,
            }),
            Kind::Caption => out.push(text(r, &wid.text, t.text, Face::Strong)),
            Kind::Hint | Kind::Label => out.push(text(r, &wid.text, t.dim, Face::Small)),
            // Three lengths on one bar: what is on the volume already, what this copy would add,
            // and what would still be free. The accent is the middle one — the only part of the
            // picture this window is about to create.
            Kind::Meter { have, add, known } => {
                out.push(Cmd::Rect { rect: r, fill: Some(t.trough), border: None, radius: 3 });
                if *known {
                    let have_w = (r.w as f32 * have.clamp(0.0, 1.0)) as i32;
                    let add_w = (r.w as f32 * add.clamp(0.0, 1.0)) as i32;
                    if have_w > 0 {
                        out.push(Cmd::Rect {
                            rect: Rect::new(r.x, r.y, have_w, r.h),
                            fill: Some(t.meter_have),
                            border: None,
                            radius: 3,
                        });
                    }
                    if add_w > 0 {
                        out.push(Cmd::Rect {
                            rect: Rect::new(r.x + have_w, r.y, add_w, r.h),
                            fill: Some(t.accent),
                            border: None,
                            radius: 3,
                        });
                    }
                }
            }
            Kind::Rule => out.push(fill(Rect::new(r.x, r.y, r.w, 1), t.rule, 0)),
            Kind::Value { placeholder } => out.push(Cmd::Text {
                rect: r,
                text: elide_start(&wid.text, Face::Path, r.w),
                color: if *placeholder { t.placeholder } else { t.text },
                face: Face::Path,
                align: Align::Left,
            }),
            // Only the next step is filled with the accent; everything else is a quiet filled
            // shape, and one that cannot be pressed is barely there.
            Kind::Button { enabled, .. } | Kind::Tool { enabled } => {
                let primary = matches!(wid.kind, Kind::Button { primary: true, .. });
                let (bg, ink) = match (primary, *enabled) {
                    (_, false) => (t.disabled, t.disabled_text),
                    (true, true) => (t.accent, t.accent_text),
                    (false, true) => (t.button, t.text),
                };
                out.push(fill(r, bg, 8));
                out.push(Cmd::Text {
                    rect: r,
                    text: elide_end(&wid.text, Face::Strong, r.w - 12),
                    color: ink,
                    face: Face::Strong,
                    align: Align::Center,
                });
            }
            Kind::Check { on, enabled } => {
                let box_y = r.y + (r.h - CHECK_BOX) / 2;
                let b = Rect::new(r.x, box_y, CHECK_BOX, CHECK_BOX);
                // A switch that `hit()` refuses must also LOOK refused. The pair to the disabled
                // button: a live-looking control that ignores the click is the same defect as a
                // dead-looking one that acts.
                let ink = if *enabled { t.check } else { t.disabled_text };
                out.push(Cmd::Rect {
                    rect: b,
                    fill: Some(if *on { ink } else { t.panel }),
                    border: Some(if *on { ink } else { t.dim }),
                    radius: 4,
                });
                if *on {
                    out.push(Cmd::Poly {
                        points: vec![(b.x + 4, b.y + 8), (b.x + 7, b.y + 11), (b.x + 12, b.y + 5)],
                        color: t.bg,
                        width: 2,
                    });
                }
                let text_x = r.x + CHECK_BOX + 8;
                out.push(Cmd::Text {
                    rect: Rect::new(text_x, r.y, r.right() - text_x, r.h),
                    text: elide_end(&wid.text, Face::Body, r.right() - text_x),
                    color: if *enabled { t.text } else { t.disabled_text },
                    face: Face::Body,
                    align: Align::Left,
                });
            }
            Kind::Progress(fill) => {
                out.push(Cmd::Rect { rect: r, fill: Some(t.trough), border: None, radius: r.h / 2 });
                // `None` is a job with no measurable length, and it leaves the trough empty
                // rather than guessing at a fraction.
                if let Some(f) = fill {
                    let done = (r.w as f32 * f.clamp(0.0, 1.0)) as i32;
                    if done > 0 {
                        out.push(Cmd::Rect {
                            rect: Rect::new(r.x, r.y, done, r.h),
                            fill: Some(t.accent),
                            border: None,
                            radius: r.h / 2,
                        });
                    }
                }
            }
            Kind::Status => out.push(text(r, &wid.text, t.dim, Face::Body)),
            Kind::LogPane => out.push(fill(r, t.log_bg, 10)),
            Kind::LogLine => out.push(Cmd::Text {
                rect: r,
                text: elide_start(&wid.text, Face::Mono, r.w),
                color: t.log_text,
                face: Face::Mono,
                align: Align::Left,
            }),
            // A page's sections are words; the one on show is in the ink and underlined.
            Kind::Tab { active, count } => {
                let words = if count.is_empty() { wid.text.clone() } else { format!("{}  {count}", wid.text) };
                out.push(Cmd::Text {
                    rect: r,
                    text: words.clone(),
                    color: if *active { t.text } else { t.dim },
                    face: Face::Strong,
                    align: Align::Center,
                });
                if *active {
                    let lw = crate::text_w(Face::Strong, &words).min(r.w);
                    out.push(fill(Rect::new(r.x + (r.w - lw) / 2, r.bottom() + 2, lw, 2), t.check, 0));
                }
            }
            Kind::Segment { on } => {
                out.push(Cmd::Rect {
                    rect: r,
                    fill: Some(if *on { t.check } else { t.panel }),
                    border: Some(if *on { t.check } else { t.border }),
                    radius: 0,
                });
                out.push(Cmd::Text {
                    rect: r,
                    text: wid.text.clone(),
                    color: if *on { t.bg } else { t.text },
                    face: Face::Strong,
                    align: Align::Center,
                });
            }
            Kind::Stat { tone } => out.push(Cmd::Text {
                rect: r,
                text: elide_end(&wid.text, Face::Figure, r.w),
                color: tone_color(t, *tone),
                face: Face::Figure,
                align: Align::Left,
            }),
            Kind::Swatch(cells) => {
                let cw = (r.w / cells.len() as i32).max(1);
                for (i, c) in cells.iter().enumerate() {
                    out.push(Cmd::Rect {
                        rect: Rect::new(r.x + i as i32 * cw, r.y, cw, r.h),
                        fill: Some(*c),
                        border: None,
                        radius: 0,
                    });
                }
                out.push(Cmd::Rect {
                    rect: Rect::new(r.x, r.y, cw * cells.len() as i32, r.h),
                    fill: None,
                    border: Some(t.border),
                    radius: 0,
                });
            }
            // A line that takes typing: the page's panel with an outline, darker while typing goes
            // to it. The ink, not the accent — the accent means bytes about to be written. The
            // caret is a bar at the end of the text, drawn in the same run so the face that draws
            // the text places it; there is no moving it, and none is needed for a key or a filter.
            Kind::Field { focused, masked, enabled, placeholder } => {
                out.push(Cmd::Rect {
                    rect: r,
                    fill: Some(if *enabled { t.panel } else { t.disabled }),
                    border: Some(if *focused { t.check } else { t.border }),
                    radius: 8,
                });
                let inner = Rect::new(r.x + 10, r.y, r.w - 20, r.h);
                if wid.text.is_empty() && !focused {
                    out.push(Cmd::Text {
                        rect: inner,
                        text: elide_end(placeholder, Face::Body, inner.w),
                        color: t.placeholder,
                        face: Face::Body,
                        align: Align::Left,
                    });
                } else {
                    let shown = if *masked { "•".repeat(wid.text.chars().count()) } else { wid.text.clone() };
                    let shown = if *focused { format!("{shown}|") } else { shown };
                    out.push(Cmd::Text {
                        rect: inner,
                        text: elide_start(&shown, Face::Mono, inner.w),
                        color: if *enabled { t.text } else { t.disabled_text },
                        face: Face::Mono,
                        align: Align::Left,
                    });
                }
            }
            // A quiet track and a thumb in the dim ink: there to be found and dragged, never the
            // thing the eye goes to.
            Kind::Scrollbar { first, visible, total, .. } => {
                out.push(Cmd::Rect { rect: r, fill: Some(t.trough), border: None, radius: 4 });
                out.push(Cmd::Rect {
                    rect: crate::thumb(r, *first, *visible, *total),
                    fill: Some(t.dim),
                    border: None,
                    radius: 4,
                });
            }
            // A card that is a choice: the chosen one is outlined twice in the ink.
            Kind::Pick { on } => {
                out.push(Cmd::Rect { rect: r, fill: Some(t.panel), border: on.then_some(t.check), radius: 10 });
                if *on {
                    out.push(Cmd::Rect {
                        rect: Rect::new(r.x + 1, r.y + 1, r.w - 2, r.h - 2),
                        fill: None,
                        border: Some(t.check),
                        radius: 9,
                    });
                }
            }
            Kind::Cell { tone, strong, mono } => {
                let face = if *mono {
                    Face::Mono
                } else if *strong {
                    Face::Strong
                } else {
                    Face::Body
                };
                out.push(Cmd::Text {
                    rect: r,
                    text: elide_end(&wid.text, face, r.w),
                    color: tone_color(t, *tone),
                    face,
                    align: Align::Left,
                });
            }
        }
        if wid.id != crate::Id::None && m.kbd == Some(wid.id) {
            for grow in [2, 3] {
                out.push(Cmd::Rect {
                    rect: Rect::new(r.x - grow, r.y - grow, r.w + 2 * grow, r.h + 2 * grow),
                    fill: None,
                    border: Some(t.check),
                    radius: 8 + grow,
                });
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// The accent means "the next thing to do", so it cannot depend on the theme — and the two
    /// themes have to actually differ, or `--dark` is a no-op nobody would notice until Windows
    /// switched on its own.
    #[test]
    fn dark_keeps_the_accent_and_flips_the_page() {
        let (l, d) = (super::Theme::light(), super::Theme::dark());
        assert_eq!(l.accent, d.accent);
        assert_eq!(l.accent_down, d.accent_down);
        let lum =
            |c: u32| (super::r_of(c) as u32 * 299 + super::g_of(c) as u32 * 587 + super::b_of(c) as u32 * 114) / 1000;
        assert!(lum(l.bg) > 200, "the light page is light");
        assert!(lum(d.bg) < 60, "the dark page is dark");
        // Text has to land on the right side of its own background in both.
        assert!(lum(l.text) < lum(l.bg));
        assert!(lum(d.text) > lum(d.bg));
        assert!(lum(d.dim) > lum(d.bg) + 40, "dim text stays readable on the dark page");
    }

    use super::*;
    use crate::{Id, Job, Running, H, W};

    fn ready() -> Model {
        let mut m = Model::new();
        m.library = Some("/music".into());
        m.volumes[0] = Some("/player".into());
        m
    }

    /// Nothing is painted outside the window. The layout test says the same of the widgets; this
    /// says it of what is actually drawn, which is not the same thing — a checkbox's tick and a
    /// button's rounded border are computed here, not there.
    #[test]
    fn nothing_is_painted_off_the_window() {
        let mut m = ready();
        m.log = (0..40).map(|i| format!("line {i}")).collect();
        let t = Theme::light();
        for (w, h) in [(W, H), (crate::MIN_W, crate::MIN_H)] {
            for c in commands(&m, w, h, &t) {
                match c {
                    Cmd::Rect { rect, .. } | Cmd::Text { rect, .. } => {
                        assert!(rect.x >= 0 && rect.y >= 0, "{rect:?}");
                        assert!(rect.right() <= w && rect.bottom() <= h, "{rect:?} in {w}x{h}");
                    }
                    Cmd::Poly { points, .. } => {
                        for (x, y) in points {
                            assert!(x >= 0 && y >= 0 && x <= w && y <= h, "({x},{y})");
                        }
                    }
                }
            }
        }
    }

    /// A disabled button is drawn differently from a live one. This is the pair to the hit test:
    /// `hit()` refuses a disabled control, so it must also *look* refused.
    #[test]
    fn a_disabled_button_does_not_look_live() {
        let t = Theme::light();
        let mut m = ready();
        // COPY is disabled until a plan exists, and PLAN is live.
        let inks = |m: &Model| -> Vec<u32> {
            commands(m, W, H, &t)
                .into_iter()
                .filter_map(|c| match c {
                    Cmd::Rect { fill: Some(f), radius: 8, .. } => Some(f),
                    _ => None,
                })
                .collect()
        };
        let before = inks(&m);
        assert!(before.contains(&t.disabled), "COPY should be drawn disabled before a plan");
        m.planned = true;
        let after = inks(&m);
        assert!(after.contains(&t.accent), "a live primary button is drawn in the accent");
        assert!(
            after.iter().filter(|c| **c == t.disabled).count() < before.iter().filter(|c| **c == t.disabled).count(),
            "planning should have lit a button up"
        );
    }

    /// While a job runs, the only thing drawn in the accent is the progress fill. Every control is drawn refused, because every control IS refused — the pair
    /// to `hit()` returning `None` for all of them.
    #[test]
    fn a_busy_window_has_no_live_looking_control() {
        let t = Theme::light();
        let mut m = ready();
        m.planned = true;
        m.running = vec![Running { job: Job::Apply, progress: Some(0.5), status: String::new() }];
        for c in commands(&m, W, H, &t) {
            if let Cmd::Rect { rect, fill: Some(f), radius, .. } = c {
                if f != t.accent {
                    continue;
                }
                assert!(rect.h == 8, "something is drawn live while a job runs: {rect:?} radius {radius}");
            }
        }
        // …and every control really is refused, so the two agree.
        for wid in layout(&m, W, H) {
            // Looking at another page while a copy runs starts and stops nothing.
            if matches!(wid.id, crate::Id::Stop | crate::Id::None | crate::Id::Tab(_) | crate::Id::Place(_)) {
                continue;
            }
            let cx = wid.rect.x + wid.rect.w / 2;
            let cy = wid.rect.y + wid.rect.h / 2;
            assert_eq!(crate::hit(&m, W, H, cx, cy), None, "{:?} still answers", wid.id);
        }
    }

    /// A long path keeps its tail, because the tail says which folder it is.
    #[test]
    fn a_long_path_is_elided_from_the_left() {
        let short = elide_start("/music", Face::Body, 400);
        assert_eq!(short, "/music");
        let long = elide_start("/home/someone/Music/Albums/Artist/1999 - The Record", Face::Body, 120);
        assert!(long.starts_with('…'), "{long}");
        assert!(long.ends_with("The Record"), "{long}");
        assert!(long.chars().count() <= Face::Body.fits(120));
    }

    /// The tick is inside its box, and only there when the switch is on.
    #[test]
    fn the_tick_is_inside_the_box_and_only_when_on() {
        let t = Theme::light();
        let mut m = ready();
        m.tab = crate::Tab::Setup;
        m.sensme = true;
        m.extras = false;
        let polys: Vec<Vec<(i32, i32)>> = commands(&m, W, H, &t)
            .into_iter()
            .filter_map(|c| match c {
                Cmd::Poly { points, .. } => Some(points),
                _ => None,
            })
            .collect();
        assert_eq!(polys.len(), 1, "one switch is on, so one tick");
        let check = layout(&m, W, H).into_iter().find(|w| w.id == Id::ToggleSensMe).unwrap();
        for (x, y) in &polys[0] {
            assert!(*x >= check.rect.x && *x <= check.rect.x + CHECK_BOX, "the tick escaped its box: {x}");
            assert!(*y >= check.rect.y && *y <= check.rect.bottom());
        }
    }

    /// A job running draws a progress bar that fills, and the trough is there either way so the
    /// window does not change height when one starts.
    #[test]
    fn progress_fills_only_while_working() {
        let t = Theme::light();
        let mut m = ready();
        let trough_and_fill = |m: &Model| {
            let mut trough = 0;
            let mut fill = 0;
            for c in commands(m, W, H, &t) {
                if let Cmd::Rect { rect, fill: Some(f), .. } = c {
                    if rect.h == 8 && f == t.trough {
                        trough += 1;
                    }
                    if rect.h == 8 && f == t.accent {
                        fill += 1;
                    }
                }
            }
            (trough, fill)
        };
        // At rest there is no bar at all: a trough with nothing in it is a control that controls
        // nothing, and the room it was holding belongs to the log.
        assert_eq!(trough_and_fill(&m), (0, 0));
        m.running = vec![Running { job: Job::Apply, progress: Some(0.5), status: String::new() }];
        assert_eq!(trough_and_fill(&m), (1, 1));
        // A job with no measurable length leaves the trough empty rather than guessing.
        m.running[0].progress = None;
        assert_eq!(trough_and_fill(&m), (1, 0));
        // A job that belongs to another page draws no bar here: its page has it.
        m.running[0].job = Job::Scan;
        assert_eq!(trough_and_fill(&m), (0, 0));
    }

    /// Every job the window can start is reachable from some button. If a `Job` is added and no
    /// button offers it, this fails rather than the job quietly being unreachable.
    #[test]
    fn every_job_has_a_button() {
        let mut m = ready();
        m.planned = true;
        // Send is only offered with something to send.
        m.palette_dir = Some("/palettes".into());
        m.palette_rows = flint_core::palette::compare(&[("slate.palette".into(), "name = Slate\n".into())], &[]);
        // Across every page: since 0.2 the tools live on the pages they belong to.
        let ids: Vec<Id> = crate::Tab::ALL
            .iter()
            .flat_map(|t| {
                let mut on = m.clone();
                on.tab = *t;
                layout(&on, W, H).into_iter().map(|w| w.id).collect::<Vec<_>>()
            })
            .collect();
        // Every Last.fm job has its button in one of the account's states, so those are drawn too.
        let mut signed_in = m.clone();
        signed_in.lastfm = crate::Lastfm { has_key: true, user: Some("someone".into()), editing: false };
        signed_in.player = crate::PlayerFacts {
            read: true,
            plays: vec![crate::PlayRow { when: 1, track: "T".into(), artist: "A".into(), kind: "PLAY".into() }],
            ..Default::default()
        };
        signed_in.likes_plan = Some(crate::LikesPlan { device_add: 1, ..Default::default() });
        let mut no_session = m.clone();
        no_session.lastfm = crate::Lastfm { has_key: true, user: None, editing: false };
        let mut typing = m.clone();
        typing.key_input = "k".into();
        typing.secret_input = "s".into();
        // The palette editor's Save, with a palette the player would load.
        let mut editing = m.clone();
        editing.palette_dir = Some("/palettes".into());
        editing.draft = crate::Draft::from_start(1);
        editing.draft.name = "Mine".into();
        // The shop's Refresh, Get all and Install, with one palette to install.
        let mut shopping = m.clone();
        shopping.palette_dir = Some("/palettes".into());
        let (id, body) = flint_core::palette::EXAMPLES[0];
        shopping.shop = crate::Shop {
            open: true,
            read: true,
            items: vec![flint_core::palette::SharedPalette::new(&format!("{id}.palette"), body)],
            ..Default::default()
        };
        // The themes page's Refresh and Install, with one theme to install on a chosen player.
        let mut theming = m.clone();
        theming.volumes[0] = Some("/player".into());
        theming.themes = crate::themes::Themes {
            read: true,
            items: vec![flint_core::theme::SharedTheme { id: "moss".into(), ..Default::default() }],
            ..Default::default()
        };
        // Take playlists back, which is only drawn once a read has found a playlist the player
        // changed, and only live with a playlists folder to put it in.
        let mut edited = m.clone();
        edited.playlists = Some("/playlists".into());
        edited.player = crate::PlayerFacts {
            read: true,
            playlists: vec![crate::PlaylistRow { name: "Late Night".into(), tracks: 3, edited: true }],
            backups: vec!["2026-10-23 183005".into()],
            ..Default::default()
        };
        edited.restore_pick = Some(0);
        // On the player ▸ Wi-Fi and radio, with a network typed in.
        let mut radio = m.clone();
        radio.wifi_name = "Home".into();
        // Moods ▸ Set up, drawn only until the model is downloaded; and once there is an analysis.
        let mut analysed = m.clone();
        analysed.moods_ready = true;
        let mut unready = m.clone();
        unready.needs_setup = true;
        unready.auto = Some(crate::Auto { on: true, status: String::new() });
        let mut ids = ids;
        let models =
            [&signed_in, &no_session, &typing, &editing, &shopping, &theming, &edited, &radio, &unready, &analysed];
        for model in models {
            for t in crate::Tab::ALL {
                let mut on = model.clone();
                on.tab = t;
                ids.extend(layout(&on, W, H).into_iter().map(|w| w.id));
            }
        }
        for job in Job::ALL {
            let id = ids.iter().copied().find(|id| crate::job_of(*id) == Some(job));
            let id = id.unwrap_or_else(|| panic!("{job:?} has no button"));
            let mut m2 = [&m]
                .into_iter()
                .chain(models)
                .find(|model| crate::live(model, id))
                .unwrap_or_else(|| panic!("{job:?}'s button is never live"))
                .clone();
            // Put back asks first: the second click starts it.
            if job == Job::Restore || matches!(job,Job::Mood(t) if t.confirm()) {
                assert_eq!(crate::click(&mut m2, id), None);
            }
            assert_eq!(crate::click(&mut m2, id), Some(job));
        }
    }
}
