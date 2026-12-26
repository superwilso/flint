//! Library: what is in the music folder. Is it lossless and tagged, its moods, and its lyrics
//! and SensMe data.

use super::*;
use crate::paint::elide_start;
use crate::Job;
use flint_core::lint::KINDS;

// ── Check ──────────────────────────────────────────────────────────────────────────────────────

/// The verdicts in the order they are drawn, with the word under each count.
pub const VERDICTS: [(&str, &str, Tone); 5] = [
    ("LOSSY", "a lossy source inside", Tone::Warn),
    ("SUSPECT", "looks lossy, unsure", Tone::Caution),
    ("UPSAMPLED", "resampled from lower", Tone::Caution),
    ("PADDED", "fewer bits than declared", Tone::Caution),
    ("DAMAGED", "will not decode cleanly", Tone::Warn),
];

/// A verdict's key (`LOSSY`) as the page says it.
fn verdict_name(v: &str) -> String {
    let mut c = v.chars();
    let first = c.next().map(String::from).unwrap_or_default();
    format!("{first}{}", c.as_str().to_ascii_lowercase())
}

fn verdict_tone(v: &str) -> Tone {
    VERDICTS.iter().find(|(k, _, _)| *k == v).map_or(Tone::Dim, |(_, _, t)| *t)
}

pub(super) fn check(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    if m.notes.is_none() && m.checked.is_none() {
        y = para(
            out,
            PAD,
            y,
            inner,
            "Finds FLACs that are not the lossless audio they claim to be, and what would look wrong or be missing \
             on the player: tags, covers, lyrics, songs filed twice and playlists. Changes nothing.",
        ) + 8;
        let note = if m.library.is_none() {
            "Choose the music folder on Home first."
        } else {
            "Files already checked are remembered, so a second run is quick."
        };
        action(out, m, y, inner, Id::Check, "Check the library", note);
        return;
    }
    // With something to show, the button and the two views of it share a line.
    let (mut x, _) = flow(out, m, PAD, y, inner, &[(Id::Check, "Check again".into())]);
    x += 12;
    let counted = |n: Option<usize>| n.map(|n| format!("  {}", thousands(n))).unwrap_or_default();
    for (lossless, label) in [
        (false, format!("Tags and files{}", counted(m.notes.as_ref().map(Vec::len)))),
        (true, format!("Lossless{}", counted(m.checked.map(|_| m.findings.len())))),
    ] {
        let width = tool_w(&label);
        let on = m.check_lossless == lossless;
        out.push(w(Id::CheckView(lossless), Rect::new(x, y, width, BTN_H), Kind::Segment { on }, label));
        x += width + 2;
    }
    if let Some(waits) = m.waits_for(Job::Check) {
        beside(out, x + 10, y, PAD + inner, &waits);
    }
    y += BTN_H + 12;
    if m.check_lossless {
        lossless(m, inner, y, bottom, out);
    } else {
        tags_and_files(m, inner, y, bottom, out);
    }
}

/// The filter over either table: text, "Show all" when anything narrows it, and how much is shown.
/// `kind` is whether a card is chosen, `one` what a card picks. Returns where the table goes.
fn filter_row(
    out: &mut Vec<Widget>,
    m: &Model,
    y: i32,
    inner: i32,
    kind: bool,
    one: &str,
    (shown, total): (usize, usize),
) -> i32 {
    let fw = (inner / 2).min(360);
    field(out, m, Field::CheckFilter, Rect::new(PAD, y, fw, BTN_H));
    let filtered = kind || !m.check_filter.trim().is_empty();
    let mut nx = PAD + fw + 14;
    if filtered {
        nx = flow(out, m, nx, y, inner, &[(Id::ClearFilter, "Show all".into())]).0 + 4;
    }
    let note = if filtered {
        format!("{} of {}", thousands(shown), thousands(total))
    } else {
        format!("Press a card to see one {one}.")
    };
    beside(out, nx, y, PAD + inner, &note);
    y + 40
}

fn tags_and_files(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    let Some(notes) = &m.notes else {
        para(out, PAD, y, inner, "Press Check again to read the tags and files.");
        return;
    };
    if notes.is_empty() {
        para(out, PAD, y, inner, "Nothing to fix: tags, covers, lyrics, duplicates and playlists all look right.");
        return;
    }
    // A card a kind, four across, each also the filter for its kind.
    let mut count = [0; KINDS.len()];
    for n in notes {
        count[n.kind] += 1;
    }
    let cw = (inner - 30) / 4;
    const CARD_H: i32 = 52;
    for (i, name) in KINDS.iter().enumerate() {
        let r = Rect::new(PAD + (i as i32 % 4) * (cw + 10), y + (i as i32 / 4) * (CARD_H + 8), cw, CARD_H);
        let some = count[i] > 0;
        if some {
            out.push(w(Id::NoteKind(i), r, Kind::Pick { on: m.check_kind == Some(i) }, ""));
        } else {
            out.push(w(Id::None, r, Kind::Card { filled: true }, ""));
        }
        // What stops the player playing is red, what shows wrongly amber, what is merely missing not.
        let tone = match i {
            0 | 1 if some => Tone::Warn,
            2..=5 if some => Tone::Caution,
            _ => Tone::Plain,
        };
        out.push(w(Id::None, Rect::new(r.x + 14, r.y + 3, r.w - 24, 26), Kind::Stat { tone }, thousands(count[i])));
        out.push(w(Id::None, Rect::new(r.x + 14, r.y + 30, r.w - 24, 18), Kind::Label, *name));
    }
    y += 2 * CARD_H + 8 + 12;

    let rows = m.note_rows();
    y = filter_row(out, m, y, inner, m.check_kind.is_some(), "kind", (rows.len(), notes.len()));
    if rows.is_empty() {
        hint(out, PAD, y, inner, "Nothing matches the filter.");
        return;
    }
    const KIND_W: i32 = 110;
    let place_w = (inner - KIND_W) * 9 / 20;
    // A path is told apart by its end.
    let end = |s: &str, width: i32| elide_start(s, Face::Body, width - 12);
    table(
        out,
        PAD,
        y,
        inner,
        bottom,
        &[("What", KIND_W), ("Where", place_w), ("What is wrong", 0)],
        &rows,
        |n| {
            // A missing file's line is mostly its path, and the kind already says what is wrong.
            let what = match n.what.strip_prefix("names a file that is not there: ") {
                Some(line) => end(line, inner - KIND_W - place_w - BAR_W - 6),
                None => n.what.clone(),
            };
            vec![
                (KINDS[n.kind].to_string(), Tone::Plain, true),
                (end(&n.place, place_w), Tone::Plain, false),
                (what, Tone::Dim, false),
            ]
        },
        m.scrolled(Area::Table),
    );
}

fn lossless(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    if m.checked.is_none() && !m.is_running(Job::Check) {
        if m.no_ffmpeg {
            y = para(
                out,
                PAD,
                y,
                inner,
                "Checking whether FLACs are lossless needs FFmpeg, which is not on this PC. The tags and files \
                 were checked without it. Get it, then press Check again.",
            ) + 8;
            let (x, _) = flow(out, m, PAD, y, inner, &[(Id::GetFfmpeg, "Get FFmpeg".into())]);
            beside(out, x + 4, y, PAD + inner, "or type this in a terminal:");
            y += 40;
            let (x, _) = flow(out, m, PAD, y, inner, &[(Id::CopyWinget, "Copy".into())]);
            beside(out, x + 4, y, PAD + inner, flint_core::engine::WINGET_FFMPEG);
        } else {
            para(out, PAD, y, inner, "The lossless check did not finish. Press Check again.");
        }
        return;
    }

    // One card a verdict, three across. Each count is also the filter for its verdict: the number
    // says how many, a click shows which.
    let count = |v: &str| m.findings.iter().filter(|f| f.verdict == v).count();
    let ok = m.checked.map(|c| c.saturating_sub(m.findings.len()));
    let cw = (inner - 20) / 3;
    const CARD_H: i32 = 58;
    for i in 0..=VERDICTS.len() {
        let r = Rect::new(PAD + (i as i32 % 3) * (cw + 10), y + (i as i32 / 3) * (CARD_H + 8), cw, CARD_H);
        let (num, name, word, tone) = match VERDICTS.get(i) {
            Some((k, word, tone)) => {
                let c = count(k);
                (m.checked.map(|_| thousands(c)), verdict_name(k), *word, if c > 0 { *tone } else { Tone::Plain })
            }
            None => (
                ok.map(thousands),
                "Fine".to_string(),
                "real lossless",
                if ok.is_some() { Tone::Ok } else { Tone::Plain },
            ),
        };
        // A verdict's card is a choice once there is something to choose between.
        if (i < VERDICTS.len() && !m.findings.is_empty()) || (i == VERDICTS.len() && !m.clean.is_empty()) {
            out.push(w(Id::Verdict(i), r, Kind::Pick { on: m.check_verdict == Some(i) }, ""));
        } else {
            out.push(w(Id::None, r, Kind::Card { filled: true }, ""));
        }
        let num = num.unwrap_or_else(|| "–".into());
        let num_w = text_w(Face::Figure, &num) + 4;
        out.push(w(Id::None, Rect::new(r.x + 14, r.y + 6, num_w, 28), Kind::Stat { tone }, num));
        let name_x = r.x + 14 + num_w + 8;
        out.push(w(Id::None, Rect::new(name_x, r.y + 10, r.right() - name_x - 10, 20), Kind::Caption, name));
        out.push(w(Id::None, Rect::new(r.x + 14, r.y + 36, r.w - 24, 18), Kind::Label, word));
    }
    y += 2 * CARD_H + 8 + 14;

    // The files that could not be read are listed at the foot.
    let log_h = if m.check_log.is_empty() { 0 } else { (m.check_log.len() as i32).min(4) * 18 + 16 };
    let bottom = if log_h > 0 {
        log_pane(out, &m.check_log, "", (PAD, bottom - log_h, inner, log_h), m.scrolled(Area::Log));
        bottom - log_h - 10
    } else {
        bottom
    };
    if m.checked.is_none() {
        hint(out, PAD, y, inner, "Checking the FLACs. The verdicts show here when it is done.");
        return;
    }
    if m.findings.is_empty() && m.check_verdict != Some(VERDICTS.len()) {
        para(out, PAD, y, inner, "Every FLAC checked is the lossless audio it claims to be. Press Fine to list them.");
        return;
    }

    // The filter: a verdict (the cards above) and text, both at once.
    let rows = m.check_rows();
    y = filter_row(out, m, y, inner, m.check_verdict.is_some(), "verdict", (rows.len(), m.findings.len()));
    if rows.is_empty() {
        hint(out, PAD, y, inner, "No flagged file matches the filter.");
        return;
    }
    let file_w = (inner - 110) / 2;
    table(
        out,
        PAD,
        y,
        inner,
        bottom,
        &[("Verdict", 110), ("File", file_w), ("Why", 0)],
        &rows,
        |f| {
            vec![
                (verdict_name(&f.verdict), verdict_tone(&f.verdict), true),
                (elide_start(&f.file, Face::Body, file_w - 12), Tone::Plain, false),
                (f.why.clone(), Tone::Dim, false),
            ]
        },
        m.scrolled(Area::Table),
    );
}

// ── Lyrics and SensMe ──────────────────────────────────────────────────────────────────────────

pub(super) fn sensme(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    let no_library = "Choose the music folder on Home first.";
    heading(out, PAD, y, "Lyrics");
    y = para(
        out,
        PAD,
        y + 26,
        inner,
        "Asks LRCLIB for synced lyrics and saves a .lrc beside each track that has none. The next copy takes \
         them to the player.",
    ) + 6;
    let note = if m.library.is_none() { no_library } else { "" };
    y = action(out, m, y, inner, Id::Lyrics, "Fetch lyrics", note) + 18;

    heading(out, PAD, y, "SensMe");
    y = para(
        out,
        PAD,
        y + 26,
        inner,
        "Sony's mood and tempo analysis, for Sony's player and Cinder 0.4. Cinder 0.5 uses Moods instead. New \
         analysis needs Music Center for PC; what it has analysed is imported, not redone.",
    ) + 8;
    // What is missing, each with the one button that gets it. Nothing is shown once both are here.
    let needs = [
        (m.no_engine, "Music Center, which has the engine, is not on this PC.", Id::GetMusicCenter, "Get Music Center"),
        (m.no_ffmpeg, "FFmpeg, which reads the music files, is not on this PC.", Id::GetFfmpeg, "Get FFmpeg"),
    ];
    for (_, text, id, label) in needs.into_iter().filter(|n| n.0) {
        let (x, _) = flow(out, m, PAD, y, inner, &[(id, label.into())]);
        beside(out, x + 4, y, PAD + inner, text);
        y += 40;
    }
    let (_, last) = flow(
        out,
        m,
        PAD,
        y,
        inner,
        &[
            (Id::Scan, "Analyse library".into()),
            (Id::Import, "Import Music Center".into()),
            (Id::PickMusicCenter, "Music Center folder…".into()),
        ],
    );
    y = last + 40;
    let note = if m.library.is_none() {
        Some(no_library.to_string())
    } else {
        m.waits_for(crate::Job::Scan)
            .or_else(|| m.music_center.as_ref().map(|d| format!("Import reads {}", d.display())))
    };
    if let Some(note) = note {
        hint(out, PAD, y, inner, &note);
        y += 22;
    }
    log_pane(
        out,
        &m.sensme_log,
        "Progress is listed here, track by track.",
        (PAD, y, inner, bottom - y),
        m.scrolled(Area::Log),
    );
}

// ── Moods ──────────────────────────────────────────────────────────────────────────────────────

/// The one thing Moods asks for next, which is its one big button.
fn moods_next(m: &Model) -> Id {
    use crate::moods::Task::*;
    // Once there is an analysis, only the player is left to say where.
    if m.moods_ready {
        if m.volumes[0].is_none() {
            Id::PickVolume(0)
        } else {
            Id::Mood(Send)
        }
    } else if m.library.is_none() {
        Id::PickLibrary
    } else if m.no_ffmpeg {
        Id::GetFfmpeg
    } else if m.needs_setup {
        Id::Mood(SetUp)
    } else {
        Id::Mood(Analyse)
    }
}

pub(super) fn moods(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    use crate::moods::Task::*;
    y = para(
        out,
        PAD,
        y,
        inner,
        "Six moods and similar songs for Cinder 0.5. Your music and its tags are not changed.",
    ) + 4;
    let next = moods_next(m);

    // ── what it needs, in the order it needs it ────────────────────────────────────────────
    const LABEL_W: i32 = 118;
    const PICK_W: i32 = 112;
    let mut step = |out: &mut Vec<Widget>, name: &str, value: String, missing: bool, button: Option<(Id, &str)>| {
        out.push(w(Id::None, Rect::new(PAD, y + 5, LABEL_W - 8, 20), Kind::Caption, name));
        out.push(w(
            Id::None,
            Rect::new(PAD + LABEL_W, y + 5, inner - LABEL_W - PICK_W - 10, 20),
            Kind::Value { placeholder: missing },
            value,
        ));
        // The big button is this row's while it is the next step, so the row has none of its own.
        if let Some((id, label)) = button.filter(|(id, _)| *id != next) {
            let rect = Rect::new(PAD + inner - PICK_W, y + 1, PICK_W, 28);
            out.push(w(id, rect, Kind::Tool { enabled: live(m, id) }, label));
        }
        y += 30;
    };
    let folder = |p: &Option<std::path::PathBuf>, none: &str| match p {
        Some(p) => (p.display().to_string(), false, "Change…"),
        None => (none.to_string(), true, "Choose…"),
    };
    let (path, missing, label) = folder(&m.library, "Not chosen");
    step(out, "Music folder", path, missing, Some((Id::PickLibrary, label)));
    if m.no_ffmpeg {
        let why = "Not found. It reads your music files.";
        step(out, "FFmpeg", why.into(), true, Some((Id::GetFfmpeg, "Get FFmpeg")));
        let line = flint_core::engine::WINGET_FFMPEG;
        step(out, "or type", line.into(), false, Some((Id::CopyWinget, "Copy")));
    } else {
        step(out, "FFmpeg", "Found".into(), false, None);
    }
    let model = if m.needs_setup { "35 MB download, once" } else { "Downloaded" };
    step(out, "Model", model.into(), m.needs_setup, None);
    for (i, (name, none)) in [("Walkman", "Not chosen: needed to send"), ("Memory card", "Optional")].iter().enumerate()
    {
        let (path, missing, label) = folder(&m.volumes[i], none);
        step(out, name, path, missing, Some((Id::PickVolume(i), label)));
    }

    // ── the next step ──────────────────────────────────────────────────────────────────────
    let label = |task: crate::moods::Task| match task {
        _ if m.mood_confirm != Some(task) => task.label(),
        Send => "Press again to send",
        Remove => "Press again to remove",
        _ => "Press again to clear",
    };
    let (main, why) = match next {
        Id::PickLibrary => ("Choose your music folder…", "Moods starts from your music."),
        Id::GetFfmpeg => ("Get FFmpeg", "Install it, then come back here. If it is still not found, open Flint again."),
        Id::Mood(SetUp) => (label(SetUp), "Downloads the model Moods listens with."),
        Id::Mood(Analyse) => ("Analyse my music", "Listens to each track on this computer."),
        Id::PickVolume(_) => ("Choose the Walkman…", "Your music is analysed. Say where to send it."),
        _ => (label(Send), "If you added music since, analyse it first."),
    };
    y += 8;
    const MAIN_W: i32 = 250;
    out.push(w(next, Rect::new(PAD, y, MAIN_W, 36), Kind::Button { primary: true, enabled: live(m, next) }, main));
    let waits = job_of(next).and_then(|j| m.waits_for(j));
    let why = match &waits {
        Some(w) => w.as_str(),
        None if m.mood_confirm.is_some() => "Press the same button again to go ahead.",
        None => why,
    };
    beside(out, PAD + MAIN_W + 14, y + 3, PAD + inner, why);
    y += 46;

    // ── the rest, quieter ──────────────────────────────────────────────────────────────────
    let rest: Vec<(Id, String)> = [Analyse, Send, Explore, Rebuild, Check, Remove, Clear]
        .into_iter()
        .filter(|t| Id::Mood(*t) != next)
        .map(|t| (Id::Mood(t), label(t).to_string()))
        .collect();
    let (_, last) = flow(out, m, PAD, y, inner, &rest);
    y = last + BTN_H + 10;
    log_pane(
        out,
        &m.mood_log,
        "Progress and how much of your music is covered are listed here.",
        (PAD, y, inner, bottom - y),
        m.scrolled(Area::Log),
    );
}
