//! The window as a whole: every page, with nothing on it, with everything on it, while a job runs
//! and with names that do not fit, from the smallest size to a large screen.

use crate::paint::{Face, Theme};
use crate::tests::full;
use crate::*;

/// Logical sizes: the smallest, the default, what a 1920×1080 screen leaves at 150 %, a 1366×768
/// one at 100 %, and a large one. Scaling only changes which of these a screen can hold: the
/// layout is in logical pixels.
const SIZES: [(i32, i32); 5] = [(MIN_W, MIN_H), (W, H), (1280, 672), (1366, 720), (1920, 1040)];

fn models() -> Vec<(&'static str, Model)> {
    let mut planned = full();
    planned.planned = true;
    planned.dest = [Some(VolumeFacts { on_device: 40 << 30, budget: 50 << 30, to_copy: 5 << 30, albums: 9 }); 2];
    planned.budget = ["999999".into(), String::new()];
    planned.foreign =
        vec![flint_core::sync::Foreign { volume: 1, name: "Music Center".into(), files: 3, playlist: false }];
    planned.pairs = vec![(flint_core::shared::Pair { keep: "A/1.flac".into(), also: "B/1.flac".into() }, true)];
    planned.auto = Some(Auto { on: true, status: "Waiting for the Walkman.".into() });
    let mut busy = full();
    for job in [Job::Apply, Job::Scan, Job::Check, Job::ReadPlayer] {
        started(&mut busy, job);
    }
    busy.running[0].progress = Some(0.5);
    let long = "A very long name that goes on and on ".repeat(6);
    let mut wide = full();
    wide.library = Some(format!("D:\\{long}").into());
    wide.playlists = Some(format!("D:\\{long}").into());
    wide.volumes = [Some(format!("\\\\{long}").into()), Some("F:\\".into())];
    wide.player.albums[0].folder = long.clone();
    wide.player.playlists[0].name = long.clone();
    wide.findings[0].file = long.clone();
    wide.notes.as_mut().unwrap()[0] = flint_core::lint::Note { kind: 1, place: long.clone(), what: long.clone() };
    wide.lastfm = Lastfm { has_key: true, user: Some(long.clone()), editing: false };
    wide.status = long.clone();
    wide.log = vec![long];
    let mut signed_in = full();
    signed_in.lastfm = Lastfm { has_key: true, user: Some("you".into()), editing: false };
    signed_in.likes_plan = Some(LikesPlan { device_add: 1, ..Default::default() });
    let mut needy = full();
    (needy.needs_setup, needy.no_ffmpeg, needy.no_engine) = (true, true, true);
    let mut lossless = full();
    lossless.check_lossless = true;
    // Ten thousand of one kind, with a filter typed.
    let mut many = full();
    let note = flint_core::lint::Note { kind: 7, place: "a".into(), what: "no lyrics".into() };
    many.notes = Some(vec![note; 10_000]);
    (many.check_kind, many.check_filter) = (Some(7), "lyr".into());
    // FFmpeg missing after a check, and Moods at each of its later steps.
    let mut no_lossless = needy.clone();
    (no_lossless.checked, no_lossless.check_lossless, no_lossless.moods_ready) = (None, true, true);
    let mut analysed = full();
    analysed.moods_ready = true;
    analysed.volumes = [None, None];
    // The two pages at their tallest while their own job runs, which takes room at the foot.
    let mut working = needy.clone();
    for job in [Job::Check, Job::Mood(moods::Task::Explore)] {
        started(&mut working, job);
    }
    working.notes = full().notes;
    working.check_log = vec!["FAILED a.flac".into(); 9];
    working.mood_log = working.check_log.clone();
    let mut failed_reads = working.clone();
    failed_reads.check_lossless = true;
    let mut picked = full();
    picked.restore_pick = Some(0);
    picked.restore_armed = true;
    vec![
        ("empty", Model::new()),
        ("full", full()),
        ("planned", planned),
        ("busy", busy),
        ("long", wide),
        ("signed in", signed_in),
        ("needy", needy),
        ("picked", picked),
        ("lossless", lossless),
        ("many", many),
        ("no lossless", no_lossless),
        ("analysed", analysed),
        ("working", working),
        ("failed reads", failed_reads),
    ]
}

fn each(mut f: impl FnMut(&str, &Model, i32, i32, &[Widget])) {
    for (name, model) in models() {
        for tab in Tab::ALL {
            let mut m = model.clone();
            m.tab = tab;
            for (w, h) in SIZES {
                f(&format!("{name}, {tab:?}, {w}x{h}"), &m, w, h, &layout(&m, w, h));
            }
        }
    }
}

/// Things that are read or pressed, as opposed to the surfaces they sit on.
fn is_leaf(k: &Kind) -> bool {
    !matches!(
        k,
        Kind::Card { .. } | Kind::Rail | Kind::LogPane | Kind::Rule | Kind::Pick { .. } | Kind::Scrollbar { .. }
    )
}

#[test]
fn everything_is_on_the_window_and_nothing_sits_on_anything_else() {
    let mut bad = std::collections::BTreeSet::new();
    each(|at, _, w, h, widgets| {
        let leaves: Vec<&Widget> = widgets.iter().filter(|x| is_leaf(&x.kind)).collect();
        for x in widgets {
            let r = x.rect;
            if r.x < 0 || r.y < 0 || r.w <= 0 || r.h <= 0 || r.right() > w || r.bottom() > h {
                bad.insert(format!("{at}: off the window: {:?} {:?} {r:?}", x.id, x.text));
            }
        }
        for (i, a) in leaves.iter().enumerate() {
            for b in &leaves[i + 1..] {
                let (p, q) = (a.rect, b.rect);
                if p.x < q.right() && q.x < p.right() && p.y < q.bottom() && q.y < p.bottom() {
                    bad.insert(format!("{at}: {:?} {:?} overlaps {:?} {:?}", a.text, p, b.text, q));
                }
            }
        }
    });
    assert!(bad.is_empty(), "{}", bad.into_iter().take(30).collect::<Vec<_>>().join("\n"));
}

/// No button, tab, title or caption is drawn with its words cut off. Paths and sentences built
/// around them may be elided; the words the window chose may not.
#[test]
fn no_label_is_cut() {
    let mut bad = std::collections::BTreeSet::new();
    each(|at, _, _, _, widgets| {
        if at.starts_with("long") {
            return;
        }
        for x in widgets {
            let (face, air) = match x.kind {
                Kind::Button { .. } | Kind::Tool { .. } => (Face::Strong, 12),
                Kind::Tab { .. } | Kind::Segment { .. } => (Face::Strong, 4),
                Kind::Nav { .. } => (Face::Heading, 24),
                Kind::Check { .. } => (Face::Body, 24),
                Kind::Head => (Face::Head, 0),
                Kind::Heading => (Face::Heading, 0),
                Kind::Caption => (Face::Strong, 0),
                Kind::Label | Kind::Hint => (Face::Small, 0),
                _ => continue,
            };
            // A tick row's words are a file or a folder, not the window's own.
            if matches!(x.id, Id::ToggleForeign(_) | Id::TogglePair(_) | Id::ToggleLikeRemoval(_)) {
                continue;
            }
            if x.text.chars().count() > face.fits(x.rect.w - air) {
                bad.insert(format!("{at}: {:?} in {}px", x.text, x.rect.w));
            }
        }
    });
    assert!(bad.is_empty(), "{}", bad.into_iter().take(30).collect::<Vec<_>>().join("\n"));
}

#[test]
fn every_page_has_its_own_controls_and_no_two_share_a_name() {
    for tab in Tab::ALL {
        let mut m = full();
        m.tab = tab;
        let ids: Vec<Id> = layout(&m, W, H).into_iter().map(|w| w.id).filter(|id| *id != Id::None).collect();
        assert!(ids.iter().any(|id| !matches!(id, Id::Place(_) | Id::Tab(_))), "{tab:?} has nothing to press");
        for (i, a) in ids.iter().enumerate() {
            // Home's "Settings" and a to-do are ways to a page, as its tab is.
            assert!(!ids[i + 1..].contains(a), "{tab:?}: {a:?} is drawn twice");
        }
    }
}

/// Tab reaches every control that a click reaches, in reading order, round and back; Enter presses
/// the one with the ring.
#[test]
fn the_keyboard_reaches_everything_and_goes_round() {
    for tab in Tab::ALL {
        let mut m = full();
        m.tab = tab;
        let order = focus_order(&m, W, H);
        let clickable: Vec<Id> = layout(&m, W, H)
            .into_iter()
            .filter(|w| hit(&m, W, H, w.rect.x + w.rect.w / 2, w.rect.y + w.rect.h / 2) == Some(w.id))
            .map(|w| w.id)
            .collect();
        assert_eq!(order, clickable, "{tab:?}");
        assert_eq!(order[0], Id::Place(Place::Home), "the rail comes first");
        for (i, id) in order.iter().enumerate() {
            step(&mut m, W, H, false);
            assert_eq!(m.kbd, Some(*id), "{tab:?}: Tab press {i}");
            assert_eq!(m.focus, if let Id::Field(f) = id { Some(*f) } else { None });
            assert_eq!(target(&m, W, H), (!matches!(id, Id::Field(_))).then_some(*id));
        }
        step(&mut m, W, H, false);
        assert_eq!(m.kbd, Some(order[0]), "{tab:?}: round to the start");
        step(&mut m, W, H, true);
        assert_eq!(m.kbd, order.last().copied(), "{tab:?}: and back");
    }
    // The ring is drawn, and only when the keyboard is in use.
    let t = Theme::dark();
    let mut m = full();
    let plain = paint::commands(&m, W, H, &t).len();
    step(&mut m, W, H, false);
    assert_eq!(paint::commands(&m, W, H, &t).len(), plain + 2);
}

/// Body text reaches 4.5 to 1 on every surface it is drawn on, in both themes. A control that
/// cannot be pressed is exempt, as it is in WCAG.
#[test]
fn text_is_readable_in_both_themes() {
    fn luminance(c: u32) -> f64 {
        let channel = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(paint::r_of(c)) + 0.7152 * channel(paint::g_of(c)) + 0.0722 * channel(paint::b_of(c))
    }
    for (name, t) in [("light", Theme::light()), ("dark", Theme::dark())] {
        let mut pairs = vec![("button", t.text, t.button), ("accent", t.accent_text, t.accent)];
        pairs.push(("pressed accent", t.accent_text, t.accent_down));
        pairs.push(("log", t.log_text, t.log_bg));
        pairs.push(("placeholder", t.placeholder, t.panel));
        for (surface, bg) in [("page", t.bg), ("panel", t.panel), ("rail", t.rail)] {
            for ink in [t.text, t.dim, t.warn, t.caution, t.ok] {
                pairs.push((surface, ink, bg));
            }
        }
        pairs.push(("the place on show", t.text, t.selected));
        for (surface, ink, bg) in pairs {
            let (a, b) = (luminance(ink), luminance(bg));
            let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
            assert!(ratio >= 4.5, "{name}: #{ink:06x} on {surface} #{bg:06x} is {ratio:.2}:1");
        }
    }
}
