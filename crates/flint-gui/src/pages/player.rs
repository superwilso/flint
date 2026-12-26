//! Player: what is on it, its plays and likes, its playlists and backups, and what a Cinder
//! player with Wi-Fi reads from it.

use super::*;
use crate::AlbumRow;

// ── On the player ──────────────────────────────────────────────────────────────────────────────

// ── Music ──────────────────────────────────────────────────────────────────────────────────────

/// What every page that reads the player says before it has.
fn not_read(m: &Model, inner: i32, y: i32, out: &mut Vec<Widget>, then: &str) {
    if m.volumes.iter().all(Option::is_none) {
        choose_player(out, m, y, inner, "No Walkman is chosen yet.");
    } else {
        para(out, PAD, y, inner, &format!("Press Read the player {then}. Reading changes nothing on it."));
    }
}

pub(super) fn music(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    if !m.player.read {
        not_read(m, inner, y, out, "to list what is on it and who put it there");
        return;
    }
    let (mut flint_n, mut flint_b, mut other_n, mut other_b) = (0usize, 0u64, 0usize, 0u64);
    for a in &m.player.albums {
        if a.by_flint {
            flint_n += 1;
            flint_b += a.bytes;
        } else {
            other_n += 1;
            other_b += a.bytes;
        }
    }
    let human = flint_core::space::human;
    let from = format!("from Flint, {}", human(flint_b));
    let others = format!("others, {}", human(other_b));
    y = stats(
        out,
        PAD,
        y,
        inner,
        &[
            (thousands(flint_n), from.as_str(), Tone::Plain),
            (thousands(other_n), others.as_str(), if other_n > 0 { Tone::Caution } else { Tone::Plain }),
            (thousands(m.player.rated), if m.player.rated == 1 { "track rated" } else { "tracks rated" }, Tone::Plain),
            (
                thousands(m.player.counted),
                if m.player.counted == 1 { "track played" } else { "tracks played" },
                Tone::Plain,
            ),
        ],
    ) + 14;
    if m.player.albums.is_empty() {
        hint(out, PAD, y, inner, "No music on the player yet.");
        return;
    }
    // A narrow window drops the two columns that matter least; the album's name takes what the
    // others leave.
    let wide = inner >= 780;
    let mut cols: Vec<(&str, i32)> = vec![("Album", 0), ("Where", 60)];
    if wide {
        cols.push(("Files", 54));
    }
    cols.push(("Size", 80));
    if wide {
        cols.push(("Format", 66));
    }
    cols.extend([("Rating", 82), ("Plays", 52), ("Put there by", 104)]);
    cols[0].1 = (inner - cols.iter().map(|c| c.1).sum::<i32>() - BAR_W - 6).max(160);
    let rows: Vec<Vec<(String, Tone, bool)>> = m
        .player
        .albums
        .iter()
        .map(|a: &AlbumRow| {
            let mut row = vec![
                (a.folder.clone(), Tone::Plain, true),
                ((if a.volume == 0 { "Player" } else { "Card" }).into(), Tone::Dim, false),
            ];
            if wide {
                row.push((thousands(a.files), Tone::Dim, false));
            }
            row.push((human(a.bytes), Tone::Dim, false));
            if wide {
                row.push((a.format.clone(), Tone::Dim, false));
            }
            row.push((stars(a.rating), Tone::Plain, false));
            row.push((if a.plays > 0 { thousands(a.plays as usize) } else { String::new() }, Tone::Dim, false));
            row.push(if a.by_flint {
                ("Flint".into(), Tone::Dim, false)
            } else {
                ("Not Flint".into(), Tone::Caution, false)
            });
            row
        })
        .collect();
    table(out, PAD, y, inner, bottom, &cols, &rows, Clone::clone, m.scrolled(Area::Table));
}

// ── Playlists and backup ───────────────────────────────────────────────────────────────────────

pub(super) fn backup(m: &Model, inner: i32, mut y: i32, out: &mut Vec<Widget>) {
    if !m.player.read {
        not_read(m, inner, y, out, "to see its playlists, the copies kept of its files and its health");
        return;
    }
    let edited = m.player.playlists.iter().filter(|p| p.edited).count();
    heading(out, PAD, y, "Playlists made on the player");
    y += 26;
    let mut said = match m.player.playlists.len() {
        0 => "None yet.".to_string(),
        1 => "1 playlist.".to_string(),
        n => format!("{} playlists.", thousands(n)),
    };
    said += &match m.player.views.len() {
        0 => String::new(),
        1 => " 1 smart playlist.".to_string(),
        n => format!(" {} smart playlists.", thousands(n)),
    };
    hint(out, PAD, y, inner, &said);
    y += 24;
    // Offered only when there is something to take: a page with nothing changed has no button
    // that could only ever be grey.
    if edited > 0 {
        let note = match m.playlists.as_deref() {
            Some(folder) => format!(
                "{edited} changed. Copies them to {} and marks them as taken on the player.",
                short(&folder.join(crate::job::PULLED_FOLDER))
            ),
            None => "Choose a playlists folder under Settings first: that is where they go.".to_string(),
        };
        y = action(out, m, y, inner, Id::PullPlaylists, "Take playlists back", &note) + 8;
    }
    y += 14;

    // Backups: the copies of the player's own files Flint took on each read, stepped through
    // newest first. Put back asks once; the second click is the one that writes.
    heading(out, PAD, y, "Backups");
    y += 26;
    match m.player.backups.len().checked_sub(1) {
        None => {
            y = para(out, PAD, y, inner, "Nothing on the player of its own to copy yet.") + 8;
        }
        Some(last) => {
            let shown = m.restore_pick.filter(|i| *i <= last).unwrap_or(last);
            let mut x = PAD;
            for (to, label, name_w) in [
                (shown.checked_sub(1), "Older", 0),
                (Some(shown), m.player.backups[shown].as_str(), 176),
                ((shown < last).then_some(shown + 1), "Newer", 0),
            ] {
                let bw = if name_w > 0 { name_w } else { tool_w(label) };
                let rect = Rect::new(x, y, bw, BTN_H);
                match to {
                    Some(i) if name_w > 0 => {
                        out.push(w(Id::PickBackup(i), rect, Kind::Segment { on: m.restore_pick == Some(i) }, label))
                    }
                    Some(i) => {
                        out.push(w(Id::PickBackup(i), rect, Kind::Tool { enabled: live(m, Id::PickBackup(i)) }, label))
                    }
                    None => out.push(w(Id::None, rect, Kind::Tool { enabled: false }, label)),
                }
                x += bw + 8;
            }
            let count = format!("{} of {}, newest first", last - shown + 1, last + 1);
            beside(out, x + 6, y, PAD + inner, &count);
            y += 40;
            // Said only of the copy on show, and only when the file is in it.
            let holds = if m.player.with_queue.contains(&m.player.backups[shown]) {
                "playlists, likes, settings, queue and Shelf"
            } else {
                "playlists, likes and settings"
            };
            let (label, note) = match m.restore_pick.and_then(|i| m.player.backups.get(i)) {
                None => {
                    ("Put back", format!("Choose a copy to put back its {holds}. Accounts and Wi-Fi are not in it."))
                }
                Some(name) if m.restore_armed => {
                    ("Press again to put it back", format!("Replaces the player's {holds} with the copy of {name}."))
                }
                Some(name) => {
                    ("Put back", format!("Puts back the {holds} of {name}; the player is copied first, as it is."))
                }
            };
            y = action(out, m, y, inner, Id::Restore, label, &note) + 8;
        }
    }
    y += 14;

    // Health: what Cinder's files on the drive say about the last start, for a bug report.
    if !m.player.health.is_empty() {
        heading(out, PAD, y, "Health");
        y = action(
            out,
            m,
            y + 26,
            inner,
            Id::CopyReport,
            "Copy a report",
            "This and the end of the player's logs, on the clipboard, to paste into an issue.",
        ) + 8;
        for line in &m.player.health {
            hint(out, PAD, y, inner, line);
            y += 18;
        }
    }
}

// ── Wi-Fi and radio ────────────────────────────────────────────────────────────────────────────

/// The files a Cinder player with Wi-Fi reads from its internal memory
/// (`flint_core::player_net`). The stations take what is left down to `bottom`; the rest are
/// counted, and `flint player` lists them all.
pub(super) fn wifi_radio(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    y = para(out, PAD, y, inner, "What a Cinder player with Wi-Fi reads from its internal memory.") + 8;
    if m.volumes[0].is_none() {
        choose_player(out, m, y, inner, "Cinder reads these from the player's internal memory, so choose it first.");
        return;
    }
    let net = &m.player.net;
    let field_w = ((inner - 160) / 2).min(240);

    heading(out, PAD, y, "Networks to join");
    y += 28;
    field(out, m, Field::WifiName, Rect::new(PAD, y, field_w, BTN_H));
    field(out, m, Field::WifiPassword, Rect::new(PAD + field_w + 10, y, field_w, BTN_H));
    flow(out, m, PAD + 2 * field_w + 20, y, inner, &[(Id::AddWifi, "Add network".into())]);
    y += 40;
    let waiting = if net.wifi_waiting.is_empty() {
        "The player takes a network in when Wi-Fi next turns on.".to_string()
    } else {
        format!("Waiting for the player: {}", net.wifi_waiting.join(", "))
    };
    hint(out, PAD, y, inner, &waiting);
    y += 34;

    heading(out, PAD, y, "ListenBrainz");
    y += 28;
    let label = if m.lb_token.trim().is_empty() && net.listenbrainz { "Take the token off" } else { "Save token" };
    let token_w = 2 * field_w + 10;
    field(out, m, Field::ListenBrainz, Rect::new(PAD, y, token_w, BTN_H));
    flow(out, m, PAD + token_w + 10, y, inner, &[(Id::SaveListenBrainz, label.into())]);
    y += 40;
    let state = if net.listenbrainz {
        "The token is on the player, which sends its plays with it."
    } else {
        "No ListenBrainz token on the player."
    };
    hint(out, PAD, y, inner, state);
    y += 34;

    heading(out, PAD, y, "Internet radio");
    y += 28;
    let add = tool_w("Add station");
    field(out, m, Field::StationName, Rect::new(PAD, y, field_w.min(190), BTN_H));
    let url_x = PAD + field_w.min(190) + 10;
    let url_w = PAD + inner - url_x - add - 10;
    field(out, m, Field::StationUrl, Rect::new(url_x, y, url_w, BTN_H));
    flow(out, m, url_x + url_w + 10, y, inner, &[(Id::AddStation, "Add station".into())]);
    y += 40;
    if net.stations.is_empty() {
        hint(out, PAD, y, inner, "No radio stations on the player yet.");
        return;
    }
    // Room for the rows, keeping a line for the count when they do not all fit.
    let fits = ((bottom - y) / 34).max(0) as usize;
    let shown = if net.stations.len() <= fits { fits } else { ((bottom - y - 22) / 34).max(0) as usize };
    let remove = tool_w("Remove");
    for (i, st) in net.stations.iter().enumerate().take(shown) {
        const NAME_W: i32 = 180;
        out.push(w(Id::None, Rect::new(PAD, y + 5, NAME_W, 20), Kind::Caption, st.name.clone()));
        hint(out, PAD + NAME_W + 12, y + 6, inner - NAME_W - remove - 26, &st.url);
        flow(out, m, PAD + inner - remove, y, inner, &[(Id::RemoveStation(i), "Remove".into())]);
        y += 34;
    }
    if let Some(more) = net.stations.len().checked_sub(shown).filter(|n| *n > 0) {
        hint(out, PAD, y, inner, &format!("{more} more on the player: flint player lists and removes them all."));
    }
}

/// An album's rating as stars, the way the player draws it. Nothing for an album with no rated
/// track: an empty cell says "not rated" without five outlines on every row.
fn stars(rating: Option<u8>) -> String {
    "★".repeat(usize::from(rating.unwrap_or(0).min(5)))
}

/// `1695456840` → `23 Sep 2023 08:14` (UTC — the log does not say which zone the player was in).
pub fn when(ts: i64) -> String {
    if ts <= 0 {
        return "—".into();
    }
    let days = ts.div_euclid(86_400);
    let secs = ts.rem_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let yr = yoe + era * 400 + i64::from(mo <= 2);
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    format!("{d} {} {yr} {:02}:{:02}", MONTHS[(mo - 1) as usize], secs / 3600, secs % 3600 / 60)
}

pub(super) fn likes(m: &Model, inner: i32, mut y: i32, bottom: i32, out: &mut Vec<Widget>) {
    let have_volume = m.volumes.iter().any(Option::is_some);
    let plays = m.player.plays.iter().filter(|p| p.kind == "PLAY").count();
    let send = match plays {
        0 => "Send plays".to_string(),
        1 => "Send 1 play".to_string(),
        n => format!("Send {} plays", thousands(n)),
    };
    let mut items = vec![(Id::Scrobble, send), (Id::CompareLikes, "Compare likes".into())];
    if let Some(n) = m.likes_changes() {
        items.push((
            Id::SyncLikes,
            match n {
                0 => "Nothing to change".into(),
                1 => "Make 1 change".into(),
                n => format!("Make {} changes", thousands(n)),
            },
        ));
    }
    items.push((Id::SeedStats, "Fill in play counts".into()));
    let (_, last) = flow(out, m, PAD, y, inner, &items);
    y = last + 40;

    // Which way, and whether removals happen at all: both change what Compare finds.
    use flint_core::likes::{Direction, Side};
    let ways =
        [(Direction::Both, "Both ways"), (Direction::ToPlayer, "To the player"), (Direction::ToLastfm, "To Last.fm")];
    for (i, (d, label)) in ways.iter().enumerate() {
        out.push(w(
            Id::LikesWay(*d),
            Rect::new(PAD + i as i32 * 118, y, 118, BTN_H),
            Kind::Segment { on: m.likes_way == *d },
            *label,
        ));
    }
    // The switches go beside the ways when there is room, under them when there is not.
    let beside_ways = inner >= 740;
    let (cx, mut cy) = if beside_ways { (PAD + 374, y + 4) } else { (PAD, y + 40) };
    let checks = [
        (Id::ToggleAddOnly, m.likes_add_only, "Only add, never remove"),
        (Id::ToggleLikesPlaylist, m.likes_playlist, "Also write a Liked Songs playlist"),
        (Id::TogglePlayerSends, m.player_sends, "Let a Cinder player send its plays over Wi-Fi"),
    ];
    for (id, on, label) in checks {
        out.push(w(id, Rect::new(cx, cy, 366, 22), Kind::Check { on, enabled: live(m, id) }, label));
        cy += 25;
    }
    y = cy.max(y + BTN_H) + 6;

    // One line under them: what is missing, what is in the way, or what Compare found.
    let busy_with =
        [crate::Job::Scrobble, crate::Job::CompareLikes, crate::Job::ReadPlayer].iter().find_map(|j| m.waits_for(*j));
    let line = if !have_volume {
        "Choose the player on Home first.".to_string()
    } else if !m.lastfm.signed_in() {
        "Sending plays and keeping likes in step need Last.fm.".to_string()
    } else if let Some(why) = busy_with {
        why
    } else if let Some(p) = &m.likes_plan {
        format!(
            "To the player: {} to add, {} to take off. On Last.fm: {} to love, {} to unlove.",
            p.device_add, p.device_remove, p.lastfm_love, p.lastfm_unlove
        )
    } else if !m.player.read {
        "Read the player to see its plays; Send sends exactly the ones listed.".to_string()
    } else {
        "Compare likes shows what would change on each side before anything does.".to_string()
    };
    if have_volume && !m.lastfm.signed_in() {
        let (x, _) = flow(out, m, PAD, y, inner, &[(Id::Tab(Tab::Settings), "Set up Last.fm".into())]);
        y = beside(out, x + 4, y, PAD + inner, &line).max(y + BTN_H) + 10;
    } else {
        y = para(out, PAD, y, inner, &line) + 8;
    }

    // What the last Last.fm job said, when there is something to read — the plays it kept, the
    // loves that failed. It takes the bottom of the page and the table gives way.
    let log_h = if m.lastfm_log.is_empty() { 0 } else { 3 * 18 + 16 };
    let table_bottom = bottom - if log_h > 0 { log_h + 10 } else { 0 };
    if log_h > 0 {
        log_pane(out, &m.lastfm_log, "", (PAD, bottom - log_h, inner, log_h), m.scrolled(Area::Log));
    }
    // A comparison with removals in it: each one, ticked to happen. It takes the table's place
    // until Sync carries it out or something makes it stale.
    if let Some(p) = m.likes_plan.as_ref().filter(|p| !p.removals.is_empty()) {
        hint(out, PAD, y, inner, "Removals. Ticked ones happen; untick one to leave that like this time.");
        y += 26;
        const ROW: i32 = 24;
        let visible = p.removals.len().min(((table_bottom - y) / ROW).max(1) as usize);
        let first = m.scrolled(Area::Table).min(p.removals.len() - visible);
        for (k, (side, t)) in p.removals.iter().enumerate().skip(first).take(visible) {
            let id = Id::ToggleLikeRemoval(k);
            let what = match side {
                Side::Player => "Take off the player",
                Side::Lastfm => "Unlove on Last.fm",
            };
            out.push(w(
                id,
                Rect::new(PAD, y + (k - first) as i32 * ROW, inner - 20, 22),
                Kind::Check { on: !m.likes_leave.contains(&(*side, t.key())), enabled: live(m, id) },
                format!("{what}: {}, {}", t.artist, t.title),
            ));
        }
        if p.removals.len() > visible {
            scrollbar(out, Area::Table, (PAD, y, inner, visible as i32 * ROW), first, visible, p.removals.len());
        }
        return;
    }
    if !m.player.read {
        return;
    }
    let skips = m.player.plays.len() - plays;
    y = stats(
        out,
        PAD,
        y,
        inner,
        &[
            (thousands(plays), if plays == 1 { "play to send" } else { "plays to send" }, Tone::Plain),
            (thousands(skips), if skips == 1 { "skip, not sent" } else { "skips, not sent" }, Tone::Dim),
            (thousands(m.player.likes), "liked on player", Tone::Plain),
            (
                thousands(m.player.unreadable),
                if m.player.unreadable == 1 { "unreadable row" } else { "unreadable rows" },
                if m.player.unreadable > 0 { Tone::Caution } else { Tone::Plain },
            ),
        ],
    ) + 10;
    if m.player.plays.is_empty() {
        hint(out, PAD, y, inner, "No plays in the log. Cinder writes one when a track finishes.");
        return;
    }
    let rows: Vec<Vec<(String, Tone, bool)>> = m
        .player
        .plays
        .iter()
        .map(|p| {
            vec![
                (when(p.when), Tone::Dim, false),
                (p.track.clone(), Tone::Plain, true),
                (p.artist.clone(), Tone::Dim, false),
                (if p.kind == "PLAY" { "Played" } else { "Skipped" }.into(), Tone::Dim, false),
            ]
        })
        .collect();
    let track_w = (inner - 150 - 76) * 11 / 20;
    let artist_w = inner - 150 - 76 - track_w - BAR_W - 6;
    table(
        out,
        PAD,
        y,
        inner,
        table_bottom,
        &[("When", 150), ("Track", track_w), ("Artist", artist_w), ("", 0)],
        &rows,
        Clone::clone,
        m.scrolled(Area::Table),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil() {
        assert_eq!(when(0), "—");
        assert_eq!(when(86_400), "2 Jan 1970 00:00");
        assert_eq!(when(1_695_456_840), "23 Sep 2023 08:14");
        assert_eq!(when(951_782_400), "29 Feb 2000 00:00");
    }
}
