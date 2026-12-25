//! Library: what is in the music folder. Is it lossless and tagged, its moods, and its lyrics
//! and SensMe data.

use super::*;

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
    y = para(
        out,
        PAD,
        y,
        inner,
        "Finds FLACs that are not the lossless audio they claim to be, and tags that would look wrong on the \
         player. Changes nothing.",
    ) + 8;
    let label = if m.checked.is_some() { "Check again" } else { "Check the library" };
    let note = match (m.library.is_some(), m.checked) {
        (false, _) => "Choose the music folder on Home first.".to_string(),
        (true, Some(n)) => format!(
            "Checked {} FLAC{}. Files already checked are not decoded again.",
            thousands(n),
            flint_core::plural(n)
        ),
        (true, None) => "Files already checked are remembered, so a second run is quick.".to_string(),
    };
    y = action(out, m, y, inner, Id::Check, label, &note) + 16;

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

    // What the tag check found has no table of its own: it is listed at the foot of the page.
    let log_h = if m.check_log.is_empty() { 0 } else { (m.check_log.len() as i32).min(4) * 18 + 16 };
    let bottom = if log_h > 0 {
        log_pane(out, &m.check_log, "", (PAD, bottom - log_h, inner, log_h), m.scrolled(Area::Log));
        bottom - log_h - 10
    } else {
        bottom
    };
    if m.checked.is_none() {
        return;
    }
    if m.findings.is_empty() && m.check_verdict != Some(VERDICTS.len()) {
        para(out, PAD, y, inner, "Every FLAC checked is the lossless audio it claims to be. Press Fine to list them.");
        return;
    }

    // The filter: a verdict (the cards above) and text, both at once.
    let fw = (inner / 2).min(360);
    field(out, m, Field::CheckFilter, Rect::new(PAD, y, fw, BTN_H));
    let rows = m.check_rows();
    let filtered = m.check_verdict.is_some() || !m.check_filter.trim().is_empty();
    let mut nx = PAD + fw + 14;
    if filtered {
        nx = flow(out, m, nx, y, inner, &[(Id::ClearFilter, "Show all".into())]).0 + 4;
    }
    let note = if filtered {
        format!("{} of {} flagged", thousands(rows.len()), thousands(m.findings.len()))
    } else {
        "Press a card to see one verdict.".into()
    };
    beside(out, nx, y, PAD + inner, &note);
    y += 42;
    if rows.is_empty() {
        hint(out, PAD, y, inner, "No flagged file matches the filter.");
        return;
    }
    let rows: Vec<Vec<(String, Tone, bool)>> = rows
        .iter()
        .map(|f| {
            vec![
                (verdict_name(&f.verdict), verdict_tone(&f.verdict), true),
                (f.file.clone(), Tone::Plain, false),
                (f.why.clone(), Tone::Dim, false),
            ]
        })
        .collect();
    let file_w = (inner - 110) / 2;
    table(
        out,
        PAD,
        y,
        inner,
        bottom,
        &[("Verdict", 110), ("File", file_w), ("Why", 0)],
        &rows,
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

pub(super) fn moods(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    use crate::moods::Task::*;
    y = para(
        out,
        PAD,
        y,
        inner,
        "Six moods and similar songs for Cinder 0.5, worked out on this computer. Your music and its tags are \
         not changed.",
    ) + 8;
    // What is missing, each with the one button that gets it, as on the SensMe page.
    let needs = [
        (m.needs_setup, "35 MB download, once. Analyse and Rebuild need it.", Id::Mood(SetUp), SetUp.label()),
        (m.no_ffmpeg, "FFmpeg, which reads the music files, is not on this PC.", Id::GetFfmpeg, "Get FFmpeg"),
    ];
    for (_, text, id, label) in needs.into_iter().filter(|n| n.0) {
        let (x, _) = flow(out, m, PAD, y, inner, &[(id, label.into())]);
        beside(out, x + 4, y, PAD + inner, text);
        y += 40;
    }
    let button = |task: crate::moods::Task| {
        let label = match task {
            _ if m.mood_confirm != Some(task) => task.label(),
            Send => "Press again to send",
            Remove => "Press again to remove",
            _ => "Press again to clear",
        };
        (Id::Mood(task), label.to_string())
    };
    heading(out, PAD, y, "On this computer");
    let (_, last) =
        flow(out, m, PAD, y + 28, inner, &[button(Analyse), button(Rebuild), button(Explore), button(Clear)]);
    y = last + 46;
    heading(out, PAD, y, "On the Walkman");
    let (_, last) = flow(out, m, PAD, y + 28, inner, &[button(Check), button(Send), button(Remove)]);
    y = last + 42;
    let msg = if m.mood_confirm.is_some() {
        "Press the same button again to go ahead."
    } else if m.needs_setup {
        "Press Set up first: the analysis needs its model."
    } else if m.library.is_none() {
        "Choose your music folder on Home first."
    } else {
        "Send uses the drives chosen on Home. Clearing only removes what can be worked out again."
    };
    y = para(out, PAD, y, inner, msg) + 8;
    log_pane(
        out,
        &m.mood_log,
        "Progress and how much of your music is covered are listed here.",
        (PAD, y, inner, bottom - y),
        m.scrolled(Area::Log),
    );
}
