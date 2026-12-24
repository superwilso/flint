//! Settings: the folders and drives, the Last.fm account, and how Flint looks.

use super::*;
use crate::ThemePref;

/// The x of a value beside its label.
const VALUE_X: i32 = PAD + 140;

// ── Folders and drives ─────────────────────────────────────────────────────────────────────────

/// What Flint copies from and to. All of it is chosen once, which is why it is not on Home.
pub(super) fn setup(m: &Model, inner: i32, mut y: i32, out: &mut Vec<Widget>) {
    const BTNS: i32 = 210;
    // Each row's buttons, right against the margin, in the order given.
    let buttons = |out: &mut Vec<Widget>, y: i32, items: &[(Id, &str)]| {
        let mut x = PAD + inner;
        for (id, label) in items.iter().rev() {
            x -= tool_w(label);
            out.push(w(*id, Rect::new(x, y + 11, tool_w(label), BTN_H), Kind::Tool { enabled: live(m, *id) }, *label));
            x -= 8;
        }
    };
    let or = |p: &Option<std::path::PathBuf>, none: &str| {
        p.as_ref().map_or_else(|| none.to_string(), |p| p.display().to_string())
    };

    buttons(out, y, &[(Id::PickLibrary, "Choose…")]);
    y = row(out, y, inner, "Music folder", &or(&m.library, "No folder chosen."), BTNS);
    let mut items = vec![(Id::PickPlaylists, "Choose…")];
    if m.playlists.is_some() {
        items.insert(0, (Id::ClearPlaylists, "Clear"));
    }
    buttons(out, y, &items);
    y = row(out, y, inner, "Playlists", &or(&m.playlists, "None. Only needed to copy playlists."), BTNS);

    for (i, title) in ["Player", "Memory card"].iter().enumerate() {
        let mut items = vec![(Id::PickVolume(i), "Choose…")];
        if m.volumes[i].is_some() {
            items.insert(0, (Id::ClearVolume(i), "Clear"));
        }
        buttons(out, y, &items);
        // The limit, beside the drive it limits: blank is the whole drive.
        const FIELD_W: i32 = 100;
        const UNIT_W: i32 = 80;
        let fx = PAD + inner - BTNS - FIELD_W - UNIT_W;
        if m.volumes[i].is_some() {
            field(out, m, Field::Budget(i as u8), Rect::new(fx, y + 11, FIELD_W, BTN_H));
            hint(out, fx + FIELD_W + 8, y + 18, UNIT_W - 12, "GB limit");
        }
        let none = if i == 0 { "Not chosen." } else { "Not chosen. Optional." };
        y = row(out, y, inner, title, &or(&m.volumes[i], none), BTNS + FIELD_W + UNIT_W);
    }

    const ADDRESS_W: i32 = 200;
    let use_w = tool_w("Use address");
    buttons(out, y, &[(Id::UseAddress, "Use address")]);
    field(out, m, Field::PlayerAddress, Rect::new(PAD + inner - use_w - 8 - ADDRESS_W, y + 11, ADDRESS_W, BTN_H));
    y = row(out, y, inner, "Over Wi-Fi", "Instead of the cable, from the player's screen.", ADDRESS_W + use_w + 8) + 8;

    for (id, on, label) in [
        (Id::ToggleSensMe, m.sensme, "Put SensMe tags on the copies (Sony's player and Cinder 0.4)"),
        (Id::ToggleExtras, m.extras, "Copy cover pictures and lyrics beside each album"),
    ] {
        out.push(w(id, Rect::new(PAD, y, inner, 26), Kind::Check { on, enabled: live(m, id) }, label));
        y += 30;
    }
    crate::auto::settings_group(m, y + 6, inner, out);
}

// ── Last.fm account ────────────────────────────────────────────────────────────────────────────

/// Two steps, each a button. A key first, because Last.fm gives every application its own and
/// Flint, being open source, cannot ship one without publishing its secret. Then signing in, which
/// happens on Last.fm's own page in the browser: no password is ever typed into Flint.
pub(super) fn accounts(m: &Model, inner: i32, mut y: i32, out: &mut Vec<Widget>) {
    let label =
        |out: &mut Vec<Widget>, y: i32, t: &str| out.push(w(Id::None, Rect::new(PAD, y + 7, 130, 20), Kind::Label, t));
    let value_w = inner - (VALUE_X - PAD);
    y = para(
        out,
        PAD,
        y,
        inner,
        "Signing in lets Flint send the player's plays to Last.fm and keep likes in step with loved tracks. \
         Both are under Player.",
    ) + 10;
    let lf = &m.lastfm;
    let said = m.footer_job(Tab::Settings).filter(|r| !r.status.is_empty()).map(|r| r.status.clone());
    if !lf.has_key || lf.editing {
        let fw = value_w.min(400);
        label(out, y, "API key");
        field(out, m, Field::ApiKey, Rect::new(VALUE_X, y, fw, 30));
        y += 38;
        label(out, y, "Shared secret");
        field(out, m, Field::ApiSecret, Rect::new(VALUE_X, y, fw, 30));
        y += 38;
        let mut items =
            vec![(Id::LastfmSaveKey, "Save".to_string()), (Id::LastfmGetKey, "Get a key on last.fm".into())];
        if lf.editing && lf.has_key {
            items.push((Id::LastfmKeepKey, "Keep the saved key".into()));
        }
        flow(out, m, VALUE_X, y, inner, &items);
        y += 40;
        let note = said.unwrap_or_else(|| {
            "Make one on last.fm (any name, no callback URL), then paste the key and the secret here.".into()
        });
        para(out, VALUE_X, y, value_w, &note);
    } else {
        label(out, y, "Account");
        out.push(w(
            Id::None,
            Rect::new(VALUE_X, y + 6, value_w, 22),
            Kind::Value { placeholder: lf.user.is_none() },
            lf.account(),
        ));
        y += 40;
        if m.is_running(crate::Job::LastfmSignIn) {
            out.push(w(Id::Stop, Rect::new(VALUE_X, y, 150, BTN_H), Kind::Tool { enabled: true }, "Stop waiting"));
        } else if lf.user.is_some() {
            flow(
                out,
                m,
                VALUE_X,
                y,
                inner,
                &[(Id::LastfmSignOut, "Sign out".into()), (Id::LastfmChangeKey, "Change key".into())],
            );
        } else {
            flow(
                out,
                m,
                VALUE_X,
                y,
                inner,
                &[(Id::LastfmSignIn, "Sign in with Last.fm".into()), (Id::LastfmChangeKey, "Change key".into())],
            );
        }
        y += 40;
        let note = said.unwrap_or_else(|| match lf.user {
            Some(_) => {
                "Flint keeps a session key, never your password. Revoke it at last.fm/settings/applications.".into()
            }
            None => "Opens Last.fm in your browser. Allow Flint there, and this window notices by itself.".into(),
        });
        para(out, VALUE_X, y, value_w, &note);
    }
}

// ── Appearance and about ───────────────────────────────────────────────────────────────────────

pub(super) fn about(m: &Model, inner: i32, mut y: i32, out: &mut Vec<Widget>) {
    let label =
        |out: &mut Vec<Widget>, y: i32, t: &str| out.push(w(Id::None, Rect::new(PAD, y + 7, 130, 20), Kind::Label, t));
    let value_w = inner - (VALUE_X - PAD);
    heading(out, PAD, y, "Appearance");
    y += 30;
    label(out, y, "Theme");
    for (i, p) in ThemePref::ALL.iter().enumerate() {
        out.push(w(
            Id::Theme(*p),
            Rect::new(VALUE_X + i as i32 * 96, y, 96, BTN_H),
            Kind::Segment { on: m.theme == *p },
            p.label(),
        ));
    }
    y += 40;
    y = para(out, VALUE_X, y, value_w, "System follows Windows, and changes with it while Flint is open.") + 20;

    heading(out, PAD, y, "About");
    y += 30;
    label(out, y, "Analysis cache");
    out.push(w(
        Id::None,
        Rect::new(VALUE_X, y + 6, value_w, 22),
        Kind::Value { placeholder: false },
        m.cache_dir.clone(),
    ));
    y += 34;
    y = para(
        out,
        VALUE_X,
        y,
        value_w,
        "SensMe and check results, and the Last.fm sign-in. Deleting it only means the next run does the work again.",
    ) + 16;
    label(out, y, "Version");
    out.push(w(
        Id::None,
        Rect::new(VALUE_X, y + 6, value_w, 22),
        Kind::Value { placeholder: false },
        env!("CARGO_PKG_VERSION"),
    ));
    y += 38;
    y = para(out, VALUE_X, y, value_w, "MIT licence. github.com/superwilso/flint") + 10;
    flow(out, m, VALUE_X, y, inner, &[(Id::Licences, "Licences".into())]);
}
