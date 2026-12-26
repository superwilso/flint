//! The Library pages: what a check found in the tags and files, and Moods' one next step.

use crate::job::Update;
use crate::moods::Task::*;
use crate::*;
use flint_core::lint::Note;

fn drawn(m: &Model) -> Vec<Widget> {
    layout(m, MIN_W, MIN_H)
}

fn has(m: &Model, id: Id) -> bool {
    drawn(m).iter().any(|w| w.id == id)
}

fn says(m: &Model, text: &str) -> bool {
    drawn(m).iter().any(|w| w.text.contains(text))
}

/// The "where" column of the table on show.
fn places(m: &Model) -> Vec<String> {
    drawn(m).iter().filter(|w| w.text.starts_with("album ")).map(|w| w.text.clone()).collect()
}

fn checking() -> Model {
    let mut m = Model::new();
    m.library = Some("/music".into());
    m.tab = Tab::Check;
    started(&mut m, Job::Check);
    m
}

#[test]
fn findings_have_a_table_filtered_by_kind_and_by_text() {
    let mut m = checking();
    let note = |kind, place: &str, what: &str| Note { kind, place: place.into(), what: what.into() };
    let rows = vec![
        note(2, "album split", "shows as 2 albums"),
        note(6, "album bare", "no cover"),
        note(6, "album plain", "no cover"),
    ];
    update(&mut m, Job::Check, Update::Notes(rows));
    assert_eq!(places(&m), ["album split", "album bare", "album plain"]);
    assert!(says(&m, "Tags and files  3"));
    // A kind with nothing in it is not a choice.
    assert!(!has(&m, Id::NoteKind(0)) && has(&m, Id::NoteKind(6)));
    click(&mut m, Id::NoteKind(6));
    assert_eq!(places(&m), ["album bare", "album plain"]);
    assert!(says(&m, "2 of 3"));
    click(&mut m, Id::Field(Field::CheckFilter));
    paste(&mut m, "PLAIN");
    assert_eq!(places(&m), ["album plain"]);
    click(&mut m, Id::ClearFilter);
    assert_eq!(places(&m).len(), 3);
    // The lossless verdicts are one press away, and back.
    click(&mut m, Id::CheckView(true));
    assert!(places(&m).is_empty() && says(&m, "Checking the FLACs"));
    click(&mut m, Id::CheckView(false));
    assert_eq!(places(&m).len(), 3);
    // A second check starts from nothing.
    finished(&mut m, Job::Check, Ok(String::new()));
    started(&mut m, Job::Check);
    assert!(m.notes.is_none() && m.checked.is_none() && places(&m).is_empty());
}

#[test]
fn nothing_found_says_so_and_ten_thousand_draw_only_what_shows() {
    let mut m = checking();
    update(&mut m, Job::Check, Update::Notes(Vec::new()));
    assert!(says(&m, "Nothing to fix"));
    let many = (0..10_000).map(|i| Note { kind: 7, place: format!("album {i:05}"), what: "no lyrics".into() });
    update(&mut m, Job::Check, Update::Notes(many.collect()));
    let shown = places(&m);
    assert!((1..10).contains(&shown.len()) && shown[0] == "album 00000", "{shown:?}");
    assert!(says(&m, "10,000"));
    // To the end with the keyboard.
    assert!(nav(&mut m, MIN_W, MIN_H, Nav::End));
    assert_eq!(places(&m).last().unwrap(), "album 09999");
}

/// Without FFmpeg the job ends well, the findings stay, and the lossless side says what it needs.
#[test]
fn without_ffmpeg_the_lossless_side_offers_it() {
    let mut m = checking();
    m.no_ffmpeg = true;
    update(&mut m, Job::Check, Update::Notes(Vec::new()));
    assert!(finished(&mut m, Job::Check, Ok("Lossless was not checked".into())).is_none());
    assert!(!has(&m, Id::GetFfmpeg));
    click(&mut m, Id::CheckView(true));
    assert!(has(&m, Id::GetFfmpeg) && has(&m, Id::CopyWinget) && says(&m, "winget install Gyan.FFmpeg"));
    assert!(url_for(&m, Id::GetFfmpeg).is_some());
}

/// Moods' one big button, from an empty Flint to sending, always the next thing that is missing.
#[test]
fn moods_has_one_main_button_and_it_is_the_next_step() {
    let main = |m: &Model| -> Vec<Id> {
        drawn(m).iter().filter(|w| matches!(w.kind, Kind::Button { primary: true, .. })).map(|w| w.id).collect()
    };
    let mut m = Model::new();
    m.tab = Tab::Moods;
    (m.needs_setup, m.no_ffmpeg) = (true, true);
    assert_eq!(main(&m), [Id::PickLibrary]);
    set_path(&mut m, Id::PickLibrary, "/music".into());
    assert_eq!(main(&m), [Id::GetFfmpeg]);
    assert!(has(&m, Id::CopyWinget));
    m.no_ffmpeg = false;
    assert_eq!(main(&m), [Id::Mood(SetUp)]);
    assert!(!has(&m, Id::CopyWinget));
    finished(&mut m, Job::Mood(SetUp), Ok(String::new()));
    assert_eq!(main(&m), [Id::Mood(Analyse)]);
    // Nothing to send or explore before there is an analysis.
    assert!(!live(&m, Id::Mood(Send)) && !live(&m, Id::Mood(Explore)) && !live(&m, Id::Mood(Check)));
    finished(&mut m, Job::Mood(Analyse), Err("Cancelled".into()));
    assert_eq!(main(&m), [Id::Mood(Analyse)]);
    finished(&mut m, Job::Mood(Analyse), Ok(String::new()));
    assert_eq!(main(&m), [Id::PickVolume(0)]);
    set_path(&mut m, Id::PickVolume(0), "/player".into());
    assert_eq!(main(&m), [Id::Mood(Send)]);
    // Analysing new music stays within reach, though not without FFmpeg. Send needs none.
    assert!(live(&m, Id::Mood(Analyse)));
    m.no_ffmpeg = true;
    assert!(!live(&m, Id::Mood(Analyse)) && live(&m, Id::Mood(Send)));
    m.no_ffmpeg = false;
    // Send still asks twice.
    assert_eq!(click(&mut m, Id::Mood(Send)), None);
    assert!(says(&m, "Press again to send") && says(&m, "Press the same button again"));
    assert_eq!(click(&mut m, Id::Mood(Send)), Some(Job::Mood(Send)));
}

/// The backup page names the queue and Shelf only for a copy that holds them.
#[test]
fn the_backup_page_names_the_queue_only_when_the_copy_holds_it() {
    let mut m = Model::new();
    m.volumes[0] = Some("/player".into());
    m.tab = Tab::Backup;
    m.player = PlayerFacts { read: true, backups: vec!["old".into(), "new".into()], ..Default::default() };
    m.player.with_queue = vec!["new".into()];
    let text = |m: &Model| drawn(m).iter().map(|w| w.text.clone()).collect::<Vec<_>>().join(" ");
    assert!(text(&m).contains("queue and Shelf"));
    click(&mut m, Id::PickBackup(0));
    assert!(!text(&m).contains("queue") && text(&m).contains("settings"), "{}", text(&m));
}

/// Another music folder: what the last check found is about the old one, and goes.
#[test]
fn a_new_music_folder_clears_what_the_last_check_found() {
    let mut m = Model::new();
    set_path(&mut m, Id::PickLibrary, "/music".into());
    (m.notes, m.checked) = (Some(Vec::new()), Some(3));
    set_path(&mut m, Id::PickLibrary, "/music".into());
    assert_eq!(m.checked, Some(3), "the same folder again changes nothing");
    set_path(&mut m, Id::PickLibrary, "/other".into());
    assert_eq!((m.notes, m.checked), (None, None));
}
