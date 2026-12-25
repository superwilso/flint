//! The watcher against a stand-in player: a folder for its drive, and for its Wi-Fi share a small
//! server on 127.0.0.1 that answers as Cinder's `drive.rs` does the two requests Flint itself
//! makes. (The copying over Wi-Fi is the system's: Flint writes into the share's folder.)

use super::*;
use std::io::Read;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

/// A minimal FLAC: signature, a last-block STREAMINFO, then "audio". Tiny on purpose.
fn flac(n: usize) -> Vec<u8> {
    let mut info = vec![0u8; 34];
    info[18..26].copy_from_slice(&(n as u64 + 1).to_le_bytes());
    let mut out = crate::flac::encode_metadata(&[], &[crate::flac::Block { kind: 0, data: info }]).unwrap();
    out.extend_from_slice(b"\xff\xf8audio");
    out
}

struct Rig {
    dir: PathBuf,
    drives: Mutex<Vec<PathBuf>>,
    shares: Mutex<Vec<PathBuf>>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

impl Rig {
    fn new(name: &str) -> Rig {
        let dir = std::env::temp_dir().join(format!("flint-watch-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for sub in ["lib", "player", "data", "cache"] {
            fs::create_dir_all(dir.join(sub)).unwrap();
        }
        Rig { dir, drives: Mutex::default(), shares: Mutex::default() }
    }

    fn lib(&self) -> PathBuf {
        self.dir.join("lib")
    }

    fn player(&self) -> PathBuf {
        self.dir.join("player")
    }

    fn data(&self) -> PathBuf {
        self.dir.join("data")
    }

    fn song(&self, rel: &str, n: usize) {
        let path = self.lib().join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, flac(n)).unwrap();
    }

    fn on_player(&self, rel: &str) -> bool {
        self.player().join(rel).is_file()
    }

    fn choice(&self) -> Choice {
        Choice { library: self.lib(), playlists: None, sensme: false, extras: true, gb: Vec::new() }
    }

    fn pair(&self) -> Pairing {
        pair(&self.data(), Pairing { volumes: vec![self.player()], ..Pairing::default() }).unwrap()
    }

    fn env<R>(&self, f: impl FnOnce(&Env) -> R) -> R {
        let drives = || self.drives.lock().unwrap().clone();
        let shares = |_: &str| Ok(self.shares.lock().unwrap().clone());
        f(&Env {
            data: self.data(),
            cache: self.dir.join("cache"),
            drives: &drives,
            shares: &shares,
            network: &|_| false,
        })
    }

    /// What the window's Copy does, removals and all.
    fn copy_by_hand(&self, p: &Pairing, choice: &Choice) {
        let mut analysis = cache::Cache::open(&self.dir.join("cache")).unwrap();
        let request = sync::Request {
            library: &choice.library,
            volumes: &p.volumes,
            budget_gb: &[],
            playlists: choice.playlists.as_deref(),
            sensme: false,
            extras: true,
            shared: &[],
        };
        let mut prepared = sync::prepare(&request, &mut analysis, &mut |_| {}).unwrap();
        let out = apply::apply(
            &prepared.plan,
            &choice.library,
            &prepared.volumes,
            &mut prepared.manifests,
            |_| None,
            false,
            || false,
            |_| {},
        )
        .unwrap();
        assert_eq!(out.failed, 0);
    }

    /// A paired player that has had its first copy of one album.
    fn ready(&self) -> Pairing {
        self.song("Old/01.flac", 1);
        let p = self.pair();
        self.copy_by_hand(&p, &self.choice());
        p
    }

    fn pass_with(&self, p: &Pairing, choice: &Choice) -> Report {
        self.env(|env| pass(env, p, choice, &mut |_| {}))
    }

    fn pass(&self, p: &Pairing) -> Report {
        self.pass_with(p, &self.choice())
    }
}

/// Every file under `dir` with its bytes: to show that nothing was touched.
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() {
            out.extend(snapshot(&e.path()));
        } else {
            out.push((e.path(), fs::read(e.path()).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn pairing_marks_the_drive_and_keeps_the_address_private() {
    let rig = Rig::new("pairing");
    let card = rig.dir.join("card");
    fs::create_dir_all(card.join("MUSIC")).unwrap();
    let asked = Pairing {
        volumes: vec![rig.player(), card.join("MUSIC")],
        wifi: Some("http://192.0.2.1:8081/s3cretcode".into()),
        gb: vec![Some(2.5), None],
        no_sensme: true,
        ..Pairing::default()
    };
    let p = pair(&rig.data(), asked).unwrap();
    assert_eq!(load(&rig.data()), Some(p.clone()));
    assert_eq!(marker(&rig.player()), Some((p.id.clone(), 0)));
    assert_eq!(marker(&card), Some((p.id.clone(), 1)), "the marker is at the drive's top, not in MUSIC");
    assert_eq!(p.redact("could not read \\\\192.0.2.1@8081\\s3cretcode-sd"), "could not read \\\\192.0.2.1@8081\\…-sd");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(rig.data().join(CONF)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let missing = Pairing { volumes: vec![rig.dir.join("nowhere")], ..Pairing::default() };
    assert!(pair(&rig.data(), missing).is_err(), "the drive has to be there");

    rig.env(|env| assert!(forget(env)));
    assert_eq!(load(&rig.data()), None);
    assert!(!rig.player().join(MARKER).exists() && !card.join(MARKER).exists());
}

#[test]
fn a_first_copy_waits_for_a_click() {
    let rig = Rig::new("first");
    rig.song("New/01.flac", 1);
    let p = rig.pair();
    let before = snapshot(&rig.player());
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Held, "{}", r.message);
    assert!(r.message.contains("first copy"), "{}", r.message);
    assert_eq!(snapshot(&rig.player()), before);
}

#[test]
fn a_new_album_is_copied_and_then_there_is_nothing_to_do() {
    let rig = Rig::new("album");
    let p = rig.ready();
    rig.song("New/01.flac", 2);
    rig.song("New/02.flac", 3);
    fs::write(rig.lib().join("New/cover.jpg"), b"art").unwrap();
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert!(r.message.starts_with("copied 3 files"), "{}", r.message);
    assert!(rig.on_player("New/01.flac") && rig.on_player("New/02.flac") && rig.on_player("New/cover.jpg"));
    assert_eq!(sync::Manifest::load(&rig.player()).records.len(), 4);
    assert!(!rig.data().join(PENDING).exists());

    let before = snapshot(&rig.player());
    let manifest_written = fs::metadata(sync::Manifest::path(&rig.player())).unwrap().modified().unwrap();
    let r = rig.pass(&p);
    assert_eq!((r.state, r.message.as_str()), (State::Done, "the player is up to date"));
    assert_eq!(snapshot(&rig.player()), before);
    let manifest_now = fs::metadata(sync::Manifest::path(&rig.player())).unwrap().modified().unwrap();
    assert_eq!(manifest_now, manifest_written, "nothing is rewritten when there is nothing to do");
}

#[test]
fn a_missing_or_half_missing_music_folder_touches_nothing() {
    let rig = Rig::new("missing");
    for n in 0..30 {
        rig.song(&format!("Big/{n:02}.flac"), n + 10);
    }
    let p = rig.ready();
    let before = snapshot(&rig.player());

    // Half there: most of it gone, and something new beside it.
    fs::rename(rig.lib().join("Big"), rig.dir.join("Big")).unwrap();
    rig.song("New/01.flac", 2);
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Held, "{}", r.message);
    assert!(r.message.starts_with("30 of the 31 files"), "{}", r.message);
    assert_eq!(snapshot(&rig.player()), before);

    // There but empty, as an unmounted disk's folder is.
    fs::remove_dir_all(rig.lib()).unwrap();
    fs::create_dir_all(rig.lib()).unwrap();
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Held, "{}", r.message);
    assert_eq!(snapshot(&rig.player()), before);

    // Not there at all.
    fs::remove_dir_all(rig.lib()).unwrap();
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Later);
    assert!(r.message.contains("music folder is not there"), "{}", r.message);
    assert_eq!(snapshot(&rig.player()), before);
}

#[test]
fn nothing_is_removed_put_back_or_written_over_by_itself() {
    let rig = Rig::new("never");
    rig.song("Gone/01.flac", 11);
    rig.song("Deleted/01.flac", 12);
    rig.song("Edited/01.flac", 13);
    let p = rig.ready();

    fs::remove_file(rig.lib().join("Gone/01.flac")).unwrap();
    // Deleted on the player, unchanged on the PC.
    fs::remove_file(rig.player().join("Deleted/01.flac")).unwrap();
    // Changed on the PC: its copy is Flint's to replace.
    fs::write(rig.lib().join("Edited/01.flac"), [flac(13), b"retagged".to_vec()].concat()).unwrap();
    // Someone else's file, at a path the library has too.
    rig.song("Theirs/01.flac", 14);
    fs::create_dir_all(rig.player().join("Theirs")).unwrap();
    fs::write(rig.player().join("Theirs/01.flac"), b"put there by hand").unwrap();

    let r = rig.pass(&p);
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert!(rig.on_player("Gone/01.flac"), "a removal waits for a click");
    assert!(!rig.on_player("Deleted/01.flac"), "a deleted song was put back");
    assert_eq!(fs::read(rig.player().join("Theirs/01.flac")).unwrap(), b"put there by hand");
    assert!(fs::read(rig.player().join("Edited/01.flac")).unwrap().ends_with(b"retagged"));
    assert!(
        r.message.contains("1 removal waits") && r.message.contains("2 files changed on the player"),
        "{}",
        r.message
    );
}

#[test]
fn a_playlist_is_updated_unless_it_would_lose_a_line() {
    let rig = Rig::new("lists");
    let lists = rig.dir.join("lists");
    fs::create_dir_all(&lists).unwrap();
    rig.song("A/01.flac", 1);
    rig.song("A/02.flac", 2);
    fs::write(lists.join("mix.m3u8"), "../lib/A/01.flac\n").unwrap();
    let choice = Choice { playlists: Some(lists.clone()), ..rig.choice() };
    let p = rig.pair();
    rig.copy_by_hand(&p, &choice);

    fs::write(lists.join("mix.m3u8"), "../lib/A/01.flac\n../lib/A/02.flac\n").unwrap();
    assert_eq!(rig.pass_with(&p, &choice).state, State::Done);
    assert_eq!(fs::read_to_string(rig.player().join("mix.m3u8")).unwrap(), "A/01.flac\nA/02.flac\n");

    fs::write(lists.join("mix.m3u8"), "../lib/A/02.flac\n").unwrap();
    let r = rig.pass_with(&p, &choice);
    assert!(r.message.contains("1 playlist that would lose tracks"), "{}", r.message);
    assert_eq!(fs::read_to_string(rig.player().join("mix.m3u8")).unwrap(), "A/01.flac\nA/02.flac\n");
}

#[test]
fn a_big_change_waits_for_a_click() {
    let rig = Rig::new("big");
    let p = rig.ready();
    for n in 0..=MOST_FILES {
        rig.song(&format!("Retagged/{n:03}.flac"), n + 100);
    }
    let before = snapshot(&rig.player());
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Held, "{}", r.message);
    assert!(r.message.starts_with("501 files"), "{}", r.message);
    assert_eq!(snapshot(&rig.player()), before);
}

#[test]
fn a_pulled_cable_stops_at_once_and_the_next_pass_finishes() {
    let rig = Rig::new("pulled");
    let p = rig.ready();
    for n in 1..=4 {
        rig.song(&format!("New/{n:02}.flac"), n + 1);
    }
    let away = rig.dir.join("unplugged");
    let r = rig.env(|env| {
        pass(env, &p, &rig.choice(), &mut |line| {
            if line.ends_with("New/01.flac") {
                fs::rename(rig.player(), &away).unwrap();
            }
        })
    });
    assert_eq!(r.state, State::Later, "{}", r.message);
    assert!(r.message.contains("disconnected"), "{}", r.message);
    assert!(!rig.player().exists(), "something was written where the drive had been");
    assert!(away.join("New/01.flac").is_file() && !away.join("New/02.flac").exists());

    assert_eq!(rig.pass(&p).message, "the player is not connected");
    fs::rename(&away, rig.player()).unwrap();
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert!(r.message.starts_with("copied 3 files"), "what arrived is not copied again: {}", r.message);
    assert!((1..=4).all(|n| rig.on_player(&format!("New/{n:02}.flac"))));
    assert!(!rig.data().join(PENDING).exists());
}

/// After a kill the manifest may not name what was written. The list of what was being written
/// does, so a tagged copy (never the library's byte for byte) is still Flint's to replace.
#[test]
fn a_killed_run_finishes_its_own_files_and_clears_its_half_written_one() {
    let rig = Rig::new("killed");
    let p = rig.ready();
    rig.song("New/01.flac", 2);
    rig.song("New/02.flac", 3);
    fs::create_dir_all(rig.player().join("New")).unwrap();
    fs::write(rig.player().join("New/01.flac"), b"copied, not yet in the manifest").unwrap();
    fs::write(rig.player().join("New/.02.flac.flint-partial"), b"half").unwrap();
    fs::write(rig.data().join(PENDING), "0\tNew/01.flac\n0\tNew/02.flac\n").unwrap();
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert_eq!(fs::read(rig.player().join("New/01.flac")).unwrap(), flac(2));
    assert!(!rig.player().join("New/.02.flac.flint-partial").exists());
}

/// An upload the system drops without an error: here the file it is written to is a link to
/// nowhere. The size check sees it, and the next pass sends it again.
#[cfg(unix)]
#[test]
fn an_upload_lost_without_a_word_is_noticed_and_sent_again() {
    let rig = Rig::new("lost");
    let p = rig.ready();
    rig.song("New/01.flac", 2);
    fs::create_dir_all(rig.player().join("New")).unwrap();
    std::os::unix::fs::symlink("/dev/null", rig.player().join("New/.01.flac.flint-partial")).unwrap();
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Later, "{}", r.message);
    assert!(r.message.contains("1 did not arrive"), "{}", r.message);
    assert!(!sync::Manifest::load(&rig.player()).records.contains_key("New/01.flac"));

    let r = rig.pass(&p);
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert_eq!(fs::read(rig.player().join("New/01.flac")).unwrap(), flac(2));
}

#[test]
fn three_failures_in_a_row_stop_the_run() {
    let rig = Rig::new("dead");
    let p = rig.ready();
    for n in 1..=8 {
        rig.song(&format!("New/{n:02}.flac"), n + 1);
    }
    // A file where the album's folder has to be: every copy into it fails.
    fs::write(rig.player().join("New"), b"in the way").unwrap();
    let mut failed = 0;
    let r = rig.env(|env| pass(env, &p, &rig.choice(), &mut |l| failed += usize::from(l.starts_with("FAILED"))));
    assert_eq!(r.state, State::Later);
    assert_eq!(failed, FAILURES_IN_A_ROW);
}

#[test]
fn only_the_paired_drives_are_written_wherever_they_are() {
    let rig = Rig::new("drives");
    let card = rig.dir.join("card");
    fs::create_dir_all(&card).unwrap();
    rig.song("Old/01.flac", 1);
    let p = pair(&rig.data(), Pairing { volumes: vec![rig.player(), card.clone()], ..Pairing::default() }).unwrap();
    rig.copy_by_hand(&p, &rig.choice());
    rig.song("New/01.flac", 2);

    // The card is out: nothing goes to the drive either, or the card's albums would be copied there.
    let away = rig.dir.join("card-out");
    fs::rename(&card, &away).unwrap();
    let before = snapshot(&rig.player());
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Later);
    assert!(r.message.contains("SD card"), "{}", r.message);
    assert_eq!(snapshot(&rig.player()), before);

    // Another stick under the card's name.
    fs::create_dir_all(&card).unwrap();
    fs::write(card.join(MARKER), "somebodyelse 1\n").unwrap();
    let stranger = snapshot(&card);
    assert_eq!(rig.pass(&p).state, State::Later);
    assert_eq!(snapshot(&card), stranger);

    // The card again, and both under new letters.
    let (player2, card2) = (rig.dir.join("player2"), rig.dir.join("card2"));
    fs::rename(rig.player(), &player2).unwrap();
    fs::rename(&away, &card2).unwrap();
    *rig.drives.lock().unwrap() = vec![card.clone(), card2.clone(), player2.clone()];
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert!(player2.join("New/01.flac").is_file() || card2.join("New/01.flac").is_file());
    assert_eq!(snapshot(&card), stranger);
}

#[test]
fn a_drive_given_as_its_music_folder_is_found_under_a_new_letter() {
    let rig = Rig::new("music");
    let music = rig.player().join("MUSIC");
    fs::create_dir_all(&music).unwrap();
    rig.song("Old/01.flac", 1);
    let p = pair(&rig.data(), Pairing { volumes: vec![music], ..Pairing::default() }).unwrap();
    let moved = rig.dir.join("moved");
    fs::rename(rig.player(), &moved).unwrap();
    assert_eq!(find(&p, std::slice::from_ref(&moved)), Ok(vec![moved.join("MUSIC")]));
}

// ── Wi-Fi ────────────────────────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Share {
    code: String,
    usb: bool,
    locked: bool,
    /// Not a player: a web server with no WebDAV.
    plain: bool,
    /// What `.cinder-status` answers; `None` is a Cinder that has no such thing (404).
    status: Option<String>,
    asked: Vec<String>,
}

/// Answers on 127.0.0.1 as `drive.rs` answers OPTIONS and PROPFIND: one request a connection.
fn serve() -> (String, Arc<Mutex<Share>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let charging = Some(r#"{"charging":true,"usb":false}"#.into());
    let share = Arc::new(Mutex::new(Share { code: "abcd2345".into(), status: charging, ..Share::default() }));
    let state = share.clone();
    std::thread::spawn(move || {
        for c in listener.incoming() {
            let mut c = c.unwrap();
            let mut head = Vec::new();
            let mut buf = [0; 512];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match c.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            let line = String::from_utf8_lossy(&head).lines().next().unwrap_or("").to_string();
            let mut s = state.lock().unwrap();
            s.asked.push(line.clone());
            if line.starts_with(&format!("GET /{}/.cinder-status ", s.code)) {
                let answer = match &s.status {
                    Some(body) => format!("200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
                    None => "404 Not Found\r\nContent-Length: 0\r\n\r\n".into(),
                };
                let _ = c.write_all(format!("HTTP/1.1 {answer}").as_bytes());
                continue;
            }
            let status = if line.starts_with("OPTIONS") {
                if s.plain {
                    "200 OK"
                } else {
                    "200 OK\r\nDAV: 1, 2\r\nMS-Author-Via: DAV"
                }
            } else if s.locked {
                "429 Too Many Requests"
            } else if s.usb {
                "503 Service Unavailable"
            } else if line.split_whitespace().nth(1) == Some(&format!("/{}/", s.code)) {
                "207 Multi-Status"
            } else {
                "404 Not Found"
            };
            let _ =
                c.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
        }
    });
    (format!("http://{host}/abcd2345"), share)
}

#[test]
fn over_wifi_the_share_is_asked_first_and_the_code_stays_private() {
    let rig = Rig::new("wifi");
    let (address, share) = serve();
    assert_eq!(probe(&address), Reach::Here);
    let p = rig.ready();
    let p = Pairing { wifi: Some(address.clone()), ..p };
    rig.song("New/01.flac", 2);
    // Off the cable: the drive is now only where the share's address leads.
    let shared = rig.dir.join("shared");
    fs::rename(rig.player(), &shared).unwrap();
    *rig.shares.lock().unwrap() = vec![shared.clone()];

    let mut messages = Vec::new();
    let mut try_pass = |state: State, has: &str| {
        let r = rig.pass(&p);
        assert_eq!(r.state, state, "{}", r.message);
        assert!(r.message.contains(has), "{}", r.message);
        messages.push(r.message);
    };
    share.lock().unwrap().usb = true;
    try_pass(State::Later, "USB storage");
    share.lock().unwrap().usb = false;
    share.lock().unwrap().locked = true;
    try_pass(State::Later, "locked");
    share.lock().unwrap().locked = false;
    share.lock().unwrap().code = "changed1".into();
    try_pass(State::Held, "refuses the code");
    share.lock().unwrap().code = "abcd2345".into();
    assert!(!shared.join("New/01.flac").exists());
    try_pass(State::Done, "copied 1 file (");
    assert!(shared.join("New/01.flac").is_file());

    // A web server that is not a player is not sent the code.
    let mut s = share.lock().unwrap();
    s.plain = true;
    s.asked.clear();
    drop(s);
    try_pass(State::Later, "something else answers");
    assert_eq!(share.lock().unwrap().asked, vec!["OPTIONS / HTTP/1.1".to_string()]);

    // Nothing listening.
    let gone = Pairing { wifi: Some("http://127.0.0.1:1/abcd2345".into()), ..p.clone() };
    assert!(rig.pass(&gone).message.contains("does not answer"));
    assert!(messages.iter().all(|m| !m.contains("abcd2345")), "{messages:?}");

    // A share that is there but cannot be read: its error names the folder, and so the code.
    share.lock().unwrap().plain = false;
    let marked = rig.dir.join("abcd2345");
    fs::rename(&shared, &marked).unwrap();
    fs::create_dir_all(marked.join("flint-manifest.tsv.d")).unwrap();
    let broken = Choice { playlists: Some(rig.dir.join("abcd2345-lists")), ..rig.choice() };
    *rig.shares.lock().unwrap() = vec![marked];
    let r = rig.pass_with(&p, &broken);
    assert_eq!(r.state, State::Later);
    assert!(!r.message.contains("abcd2345") && r.message.contains('…'), "{}", r.message);
}

#[test]
fn over_wifi_a_player_set_up_with_its_card_is_asked_for_both_shares() {
    let rig = Rig::new("wifi-card");
    let (address, _) = serve();
    let card = rig.dir.join("card");
    fs::create_dir_all(&card).unwrap();
    rig.song("Old/01.flac", 1);
    let asked = Pairing { volumes: vec![rig.player(), card.clone()], wifi: Some(address), ..Pairing::default() };
    let p = pair(&rig.data(), asked).unwrap();
    rig.copy_by_hand(&p, &rig.choice());
    let (drive2, card2) = (rig.dir.join("share"), rig.dir.join("share-sd"));
    fs::rename(rig.player(), &drive2).unwrap();
    fs::rename(&card, &card2).unwrap();
    let drives = Vec::new;
    let shares = |a: &str| {
        let both = [drive2.clone(), card2.clone()];
        Ok(both[..1 + usize::from(a.ends_with("(-sd)"))].to_vec())
    };
    let env =
        Env { data: rig.data(), cache: rig.dir.join("cache"), drives: &drives, shares: &shares, network: &|_| false };
    let r = pass(&env, &p, &rig.choice(), &mut |_| {});
    assert_eq!(r.state, State::Done, "{}", r.message);
}

/// A player with one new album, off the cable and answering over Wi-Fi.
fn over_the_air(rig: &Rig) -> (Pairing, PathBuf, Arc<Mutex<Share>>) {
    let (address, share) = serve();
    let p = Pairing { wifi: Some(address), ..rig.ready() };
    for n in 1..=3 {
        rig.song(&format!("New/{n:02}.flac"), n + 1);
    }
    let shared = rig.dir.join("shared");
    fs::rename(rig.player(), &shared).unwrap();
    *rig.shares.lock().unwrap() = vec![shared.clone()];
    (p, shared, share)
}

fn times_asked(share: &Mutex<Share>) -> usize {
    share.lock().unwrap().asked.len()
}

#[test]
fn over_wifi_a_player_that_cannot_say_it_charges_is_not_copied_to_or_asked_again() {
    let rig = Rig::new("silent");
    let (p, shared, share) = over_the_air(&rig);
    share.lock().unwrap().status = None;
    let before = snapshot(&shared);
    let mut w = Watcher::new(&rig.data());
    let step = |w: &mut Watcher, now| rig.env(|env| w.step(env, &p, &rig.choice(), now, &mut |_| {}));

    let r = step(&mut w, 0).unwrap();
    assert_eq!(r.state, State::Unsaid, "{}", r.message);
    assert!(r.message.contains("use USB"), "{}", r.message);
    assert_eq!(snapshot(&shared), before);
    let asked = times_asked(&share);
    for now in (5..7200).step_by(5) {
        assert_eq!(step(&mut w, now), None);
    }
    assert_eq!(times_asked(&share), asked, "a player that cannot say was polled");

    // Something new: asked once more, and still nothing.
    rig.song("Newer/01.flac", 9);
    let looks: Vec<State> = (7200..8000).step_by(5).filter_map(|now| step(&mut w, now)).map(|r| r.state).collect();
    assert_eq!(looks, [State::Unsaid]);
    assert_eq!(snapshot(&shared), before);

    // On the cable it is copied to, charging or not.
    fs::rename(&shared, rig.player()).unwrap();
    let r = step(&mut w, 8000).unwrap();
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert!(rig.on_player("New/01.flac"));
}

#[test]
fn over_wifi_on_battery_it_waits_and_asks_seldom() {
    let rig = Rig::new("battery");
    let (p, shared, share) = over_the_air(&rig);
    share.lock().unwrap().status = Some(r#"{"charging":false}"#.into());
    let before = snapshot(&shared);
    let mut w = Watcher::new(&rig.data());
    let step = |w: &mut Watcher, now| rig.env(|env| w.step(env, &p, &rig.choice(), now, &mut |_| {}));

    assert_eq!(step(&mut w, 0).unwrap().state, State::Battery);
    assert_eq!(snapshot(&shared), before);
    let asked = times_asked(&share);
    // Longer than the player's ten minutes of Wi-Fi idle-off, so asking cannot hold it on.
    for now in (5..15 * 60).step_by(5) {
        assert_eq!(step(&mut w, now), None);
    }
    assert_eq!(times_asked(&share), asked);

    share.lock().unwrap().status = Some(r#"{"charging":true}"#.into());
    let r = step(&mut w, 15 * 60).unwrap();
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert!(shared.join("New/03.flac").is_file());
}

#[test]
fn over_wifi_a_copy_stops_when_the_player_leaves_the_charger() {
    let rig = Rig::new("unplugged-charger");
    let (p, shared, share) = over_the_air(&rig);
    let r = rig.env(|env| {
        pass(env, &p, &rig.choice(), &mut |line| {
            if line.ends_with("New/01.flac") {
                share.lock().unwrap().status = Some(r#"{"charging":false}"#.into());
            }
        })
    });
    assert_eq!(r.state, State::Later, "{}", r.message);
    assert!(shared.join("New/01.flac").is_file() && !shared.join("New/02.flac").exists());
}

/// A share the owner mounted (davfs2, Finder, a mapped drive letter) is not a cable.
#[test]
fn a_mounted_share_is_copied_to_only_while_the_player_charges() {
    let rig = Rig::new("mounted");
    let (address, share) = serve();
    let p = rig.ready();
    rig.song("New/01.flac", 2);
    let network = |v: &Path| v == rig.player();
    let drives = Vec::new;
    // Linux and macOS cannot open the address themselves.
    let shares = |_: &str| Err("connect to the player's share first".to_string());
    let env =
        Env { data: rig.data(), cache: rig.dir.join("cache"), drives: &drives, shares: &shares, network: &network };
    let run = |p: &Pairing| pass(&env, p, &rig.choice(), &mut |_| {});

    assert_eq!(run(&p).message, "the player is not connected");
    let p = Pairing { wifi: Some(address), ..p };
    share.lock().unwrap().status = None;
    assert_eq!(run(&p).state, State::Unsaid);
    assert!(!rig.on_player("New/01.flac"));
    share.lock().unwrap().status = Some(r#"{"charging":true}"#.into());
    let r = run(&p);
    assert_eq!(r.state, State::Done, "{}", r.message);
    assert!(rig.on_player("New/01.flac"));
}

// ── Staying running ──────────────────────────────────────────────────────────────────────────────

#[test]
fn a_second_watcher_refuses_to_run() {
    let rig = Rig::new("second");
    assert!(!running(&rig.data()));
    let held = lock::exclusive(&rig.data().join(ONLY_ONE)).unwrap().unwrap();
    assert!(running(&rig.data()));
    let e = rig.env(|env| run(env, &mut || None)).unwrap_err();
    assert!(e.contains("already running"), "{e}");
    drop(held);
    rig.env(|env| run(env, &mut || None)).unwrap();
}

#[test]
fn one_copy_to_a_drive_at_a_time() {
    let rig = Rig::new("lock");
    let p = rig.ready();
    rig.song("New/01.flac", 2);
    // Another process has the drive: the same lock file, opened on its own.
    let name = std::env::temp_dir().join(format!("flint-drive-{}-0.lock", p.id));
    let other = lock::exclusive(&name).unwrap().unwrap();
    let r = rig.pass(&p);
    assert_eq!(r.state, State::Later);
    assert!(r.message.contains("another Flint"), "{}", r.message);
    assert!(!rig.on_player("New/01.flac"));
    drop(other);
    assert_eq!(rig.pass(&p).state, State::Done);
}

/// The running watcher asks about the player only when there is something for it, waits for the
/// folder to hold still, and backs off a player that is not there.
#[test]
fn the_player_is_only_looked_for_when_there_is_something_to_send() {
    let rig = Rig::new("idle");
    let p = rig.ready();
    let looks = std::cell::Cell::new(0);
    let drives = || {
        looks.set(looks.get() + 1);
        Vec::new()
    };
    let shares = |_: &str| Ok(Vec::new());
    let env =
        Env { data: rig.data(), cache: rig.dir.join("cache"), drives: &drives, shares: &shares, network: &|_| false };
    let mut w = Watcher::new(&rig.data());
    let step = |w: &mut Watcher, now| w.step(&env, &p, &rig.choice(), now, &mut |_| {});

    assert_eq!(step(&mut w, 0).unwrap().state, State::Done);
    let after_first = looks.get();
    for now in (5..600).step_by(5) {
        assert_eq!(step(&mut w, now), None);
    }
    assert_eq!(looks.get(), after_first, "a player with nothing to get was looked for");
    // The next watcher remembers, and does not look either.
    let mut again = Watcher::new(&rig.data());
    assert_eq!(step(&mut again, 0), None);
    assert_eq!(looks.get(), after_first);

    // New music: seen at the next walk, sent once two looks agree.
    rig.song("New/01.flac", 2);
    assert_eq!(step(&mut w, 900), None, "it may still be being written");
    assert!(!rig.on_player("New/01.flac"));
    let r = step(&mut w, 960).unwrap();
    assert!(r.message.starts_with("copied 1 file ("), "{}", r.message);

    // A copy by hand: looked at again.
    assert_eq!(step(&mut w, 965), None);
    rig.copy_by_hand(&p, &rig.choice());
    assert_eq!(step(&mut w, 970).unwrap().state, State::Done);

    // The player is away: 15 s, 30 s, 60 s…
    rig.song("New/02.flac", 3);
    let away = rig.dir.join("away");
    fs::rename(rig.player(), &away).unwrap();
    let wifi = Pairing { wifi: Some("http://127.0.0.1:1/code1234".into()), ..p.clone() };
    let tried: Vec<u64> = (0..60)
        .map(|i| 2000 + i * 5)
        .filter(|&now| w.step(&env, &wifi, &rig.choice(), now, &mut |_| {}).is_some())
        .collect();
    // 2000 is the walk that sees the change; 2060 the one that agrees.
    assert_eq!(tried, [2060, 2075, 2105, 2165, 2285]);

    // Back on the cable: found within one tick, with no waiting out the back-off.
    fs::rename(&away, rig.player()).unwrap();
    let r = w.step(&env, &wifi, &rig.choice(), 2300, &mut |_| {}).unwrap();
    assert_eq!(r.state, State::Done, "{}", r.message);
}

#[test]
fn the_status_is_written_when_it_changes_and_the_log_stays_small() {
    let rig = Rig::new("status");
    let data = rig.data();
    note(&data, &report(State::Later, "waiting"));
    note(&data, &report(State::Later, "waiting"));
    assert_eq!(status(&data).map(|(s, _, m)| (s, m)), Some((State::Later, "waiting".into())));
    assert_eq!(fs::read_to_string(data.join(LOG)).unwrap().lines().count(), 1);
    for _ in 0..3000 {
        log(&data, &"x".repeat(200));
    }
    let size = |f: &str| fs::metadata(data.join(f)).map_or(0, |m| m.len());
    assert!(size(LOG) <= LOG_BYTES + 300 && size("watch.log.old") <= LOG_BYTES + 300);
}
