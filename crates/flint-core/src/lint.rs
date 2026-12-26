//! Tags that will look wrong on the player, found before the copy (audit G3.1).
//!
//! Cinder lists an album by its album name and its album artist, or the track artist where a file
//! has no album artist. So a folder whose files disagree on either shows up as several albums, and
//! a compilation with no album artist as one album per guest. A track with no number plays out of
//! order, and a file with no artist or title is listed under nothing useful. These show only after
//! the copy and the unplug; read from the tags, they can be fixed first.
//!
//! The unit is the sync's album, the folder holding the music ([`crate::sync::album_of`]), so disc
//! folders count with their album.
//!
//! [`library_check`] is the rest of what is worth knowing: covers and lyrics that are not there, a
//! song filed twice, a playlist naming a file that is gone. It only reports.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::sync::{album_of, SourceFile};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// The folder's files make this many albums on the player: (album, artist) as Cinder groups.
    Splits { folder: String, albums: Vec<(String, String)> },
    /// Files in a folder of several tracks with no track number.
    NoTrackNumber { folder: String, files: usize },
    /// A music file whose artist or title could not be read.
    NoTags { file: String },
    /// A FLAC wider than 24 bits. The player's decoder stalls on one, so Cinder skips it.
    TooWide { file: String, bits: u8 },
    /// No picture in the folder's first track and no cover image beside it.
    NoCover { folder: String },
    /// Tracks with no lyrics in their tags and no `.lrc` beside them.
    NoLyrics { folder: String, files: usize, of: usize },
    /// One artist, title, album and track number, in more than one file.
    Duplicate { files: Vec<String> },
    /// A playlist line that names no file.
    MissingFile { playlist: String, line: String },
}

/// The kinds of finding, worst first: the order the tables list them in.
pub const KINDS: [&str; 8] =
    ["Over 24-bit", "Missing file", "Split album", "No tags", "No numbers", "Duplicate", "No cover", "No lyrics"];

/// A finding in three parts, as the tables show it: what kind (into [`KINDS`]), where, and what is
/// wrong there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub kind: usize,
    pub place: String,
    pub what: String,
}

/// The findings as rows, by kind and then by place.
pub fn notes(findings: &[Finding]) -> Vec<Note> {
    let mut out: Vec<Note> = findings.iter().map(Finding::note).collect();
    out.sort_by_cached_key(|n| (n.kind, n.place.to_lowercase(), n.what.clone()));
    out
}

/// The rows as `flint lint --table` prints them: `kind<TAB>where<TAB>what`, one a line.
pub fn table(findings: &[Finding]) -> String {
    // A name with a tab or a line break in it must not make a column or a row of its own.
    let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
    notes(findings).iter().map(|n| format!("{}\t{}\t{}\n", KINDS[n.kind], clean(&n.place), clean(&n.what))).collect()
}

impl Finding {
    pub fn note(&self) -> Note {
        let (kind, place, what) = match self {
            Finding::TooWide { file, bits } => (
                0,
                file,
                format!("{bits}-bit, which the player cannot play; Flint copies it as 24-bit when FFmpeg is installed"),
            ),
            Finding::MissingFile { playlist, line } => (1, playlist, format!("names a file that is not there: {line}")),
            Finding::Splits { folder, albums } => {
                let names: Vec<String> = albums
                    .iter()
                    .map(|(album, artist)| {
                        format!("\"{album}\" by {}", if artist.is_empty() { "no one" } else { artist })
                    })
                    .collect();
                (2, folder, format!("shows as {} albums: {}", albums.len(), names.join(", ")))
            }
            Finding::NoTags { file } => (3, file, "no artist or title".to_string()),
            Finding::NoTrackNumber { folder, files } => {
                (4, folder, format!("{files} track{} with no number, so out of order", crate::plural(*files)))
            }
            Finding::Duplicate { files } => {
                (5, &files[0], format!("the same song {} times, also: {}", files.len(), files[1..].join(", ")))
            }
            Finding::NoCover { folder } => (6, folder, "no cover".to_string()),
            Finding::NoLyrics { folder, files, of } => {
                (7, folder, format!("no lyrics for {files} of {of} track{}", crate::plural(*of)))
            }
        };
        Note { kind, place: place.clone(), what }
    }

    /// One line, as `flint lint` prints it.
    pub fn line(&self) -> String {
        match self {
            Finding::Duplicate { files } => format!("the same song {} times: {}", files.len(), files.join(", ")),
            _ => {
                let n = self.note();
                format!("{}: {}", n.place, n.what)
            }
        }
    }
}

fn is_music(rel: &str) -> bool {
    let l = rel.to_ascii_lowercase();
    l.ends_with(".flac") || l.ends_with(".mp3")
}

/// A FLAC's bits per sample, from its STREAMINFO.
pub(crate) fn flac_bits(path: &Path) -> Option<u8> {
    let mut f = std::io::BufReader::new(std::fs::File::open(path).ok()?);
    let layout = crate::flac::read_some(&mut f, |kind| kind == 0).ok()?;
    crate::lossless::stream_info(&layout.blocks.first()?.data).map(|i| i.bits)
}

/// Read every FLAC and MP3 in `source` and report what will look wrong. Folders in path order.
pub fn lint(library: &Path, source: &[SourceFile]) -> Vec<Finding> {
    let mut folders: BTreeMap<&str, Vec<&SourceFile>> = BTreeMap::new();
    for f in source.iter().filter(|f| is_music(&f.rel)) {
        folders.entry(album_of(&f.rel)).or_default().push(f);
    }
    let mut out = Vec::new();
    for (folder, files) in folders {
        let mut albums: BTreeSet<(String, String)> = BTreeSet::new();
        let mut shown: Vec<(String, String)> = Vec::new();
        let mut unnumbered = 0;
        let mut no_tags = Vec::new();
        for f in &files {
            let path = library.join(f.rel.replace('/', std::path::MAIN_SEPARATOR_STR));
            if let Some(bits) = flac_bits(&path).filter(|&b| b > 24) {
                out.push(Finding::TooWide { file: f.rel.clone(), bits });
            }
            let Some(t) = crate::tags::read(&path) else {
                no_tags.push(f.rel.clone());
                continue;
            };
            let artist = if t.album_artist.trim().is_empty() { t.artist.trim() } else { t.album_artist.trim() };
            if albums.insert((t.album.trim().to_lowercase(), artist.to_lowercase())) {
                shown.push((t.album.trim().to_string(), artist.to_string()));
            }
            unnumbered += usize::from(t.track.split('/').next().unwrap_or("").trim().parse::<u32>().is_err());
        }
        if shown.len() > 1 {
            out.push(Finding::Splits { folder: folder.to_string(), albums: shown });
        }
        if files.len() > 1 && unnumbered > 0 {
            out.push(Finding::NoTrackNumber { folder: folder.to_string(), files: unnumbered });
        }
        out.extend(no_tags.into_iter().map(|file| Finding::NoTags { file }));
    }
    out
}

/// Is there a picture Cinder would show for the folder holding `track`? One inside the track, or
/// an image file beside it: `cover`, `folder` and the like, or the only one there.
fn has_cover(track: &Path) -> bool {
    let inside = match fs::File::open(track) {
        Ok(f) => {
            let mut f = io::BufReader::new(f);
            if track.extension().is_some_and(|e| e.eq_ignore_ascii_case("flac")) {
                crate::flac::read_some(&mut f, |_| false).is_ok_and(|l| l.blocks.iter().any(|b| b.kind == 6))
            } else {
                crate::id3::read_tag(&mut f).ok().flatten().is_some_and(|t| t.frames.iter().any(|f| &f.id == b"APIC"))
            }
        }
        Err(_) => false,
    };
    inside || {
        let images: Vec<String> = track
            .parent()
            .and_then(|d| fs::read_dir(d).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_ascii_lowercase();
                let (stem, ext) = name.rsplit_once('.')?;
                matches!(ext, "jpg" | "jpeg" | "png").then(|| stem.to_string())
            })
            .collect();
        let named = ["cover", "folder", "front", "album", "albumart", "albumartsmall"];
        images.len() == 1 || images.iter().any(|i| named.contains(&i.as_str()))
    }
}

/// Covers, lyrics, songs filed twice, and playlist lines naming nothing. `playlists` is the folder
/// a sync takes them from.
pub fn library_check(library: &Path, source: &[SourceFile], playlists: Option<&Path>) -> io::Result<Vec<Finding>> {
    let full = |rel: &str| library.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
    // By the folder the tracks are in, not the album: that is where the player looks for a cover.
    let mut folders: BTreeMap<&str, Vec<&SourceFile>> = BTreeMap::new();
    for f in source.iter().filter(|f| is_music(&f.rel)) {
        folders.entry(f.rel.rsplit_once('/').map_or("", |(d, _)| d)).or_default().push(f);
    }
    let mut covers = Vec::new();
    let mut lyrics = Vec::new();
    let mut songs: BTreeMap<[String; 4], Vec<String>> = BTreeMap::new();
    for (folder, files) in folders {
        let folder = if folder.is_empty() { "(the music folder itself)" } else { folder };
        if !has_cover(&full(&files[0].rel)) {
            covers.push(Finding::NoCover { folder: folder.to_string() });
        }
        let mut without = 0;
        for f in &files {
            let path = full(&f.rel);
            let tags = crate::tags::read(&path);
            let in_tags = tags.as_ref().is_some_and(|t| t.lyrics != crate::tags::Lyrics::None);
            without += usize::from(!in_tags && !path.with_extension("lrc").is_file());
            if let Some(t) = tags {
                let track = t.track.split('/').next().unwrap_or("").trim().to_string();
                let key = [t.artist, t.title, t.album].map(|s| s.trim().to_lowercase());
                let [artist, title, album] = key;
                songs.entry([artist, title, album, track]).or_default().push(f.rel.clone());
            }
        }
        if without > 0 {
            lyrics.push(Finding::NoLyrics { folder: folder.to_string(), files: without, of: files.len() });
        }
    }
    let mut out = covers;
    out.extend(songs.into_values().filter(|f| f.len() > 1).map(|files| Finding::Duplicate { files }));
    if let Some(dir) = playlists {
        let mut lists: Vec<PathBuf> =
            fs::read_dir(dir)?.collect::<io::Result<Vec<_>>>()?.iter().map(|e| e.path()).collect();
        lists.sort();
        for list in lists {
            let extension = list.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
            if !extension.is_some_and(|e| ["m3u", "m3u8", "mbp"].contains(&e.as_str())) {
                continue;
            }
            let playlist = list.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            for line in crate::sync::playlist_lines(&list)? {
                // A stream is not a file. A relative line is beside the playlist, or, as the sync
                // also reads it, in the library.
                let there = line.contains("://") || dir.join(&line).is_file() || library.join(&line).is_file();
                if !there {
                    out.push(Finding::MissingFile { playlist: playlist.clone(), line });
                }
            }
        }
    }
    out.extend(lyrics);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A FLAC with a VORBIS_COMMENT block holding `fields`, and nothing else.
    fn flac(fields: &[(&str, &str)]) -> Vec<u8> {
        let mut vc = Vec::new();
        vc.extend_from_slice(&0u32.to_le_bytes());
        vc.extend_from_slice(&(fields.len() as u32).to_le_bytes());
        for (k, v) in fields {
            let kv = format!("{k}={v}");
            vc.extend_from_slice(&(kv.len() as u32).to_le_bytes());
            vc.extend_from_slice(kv.as_bytes());
        }
        let mut b = b"fLaC".to_vec();
        b.push(0); // STREAMINFO, not last
        b.extend_from_slice(&[0, 0, 34]);
        b.extend_from_slice(&[0u8; 34]);
        b.push(0x80 | 4); // VORBIS_COMMENT, last
        b.extend_from_slice(&(vc.len() as u32).to_be_bytes()[1..]);
        b.extend_from_slice(&vc);
        b
    }

    #[test]
    fn covers_lyrics_duplicates_and_broken_playlists_are_reported() {
        let d = std::env::temp_dir().join(format!("flint-check-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let lists = d.join("lists");
        fs::create_dir_all(&lists).unwrap();
        let song = |title: &str, track: &str, extra: (&str, &str)| {
            flac(&[("ARTIST", "Blur"), ("TITLE", title), ("ALBUM", "Parklife"), ("TRACKNUMBER", track), extra])
        };
        let mut source = Vec::new();
        let mut put = |rel: &str, bytes: Vec<u8>| {
            let p = d.join("lib").join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, bytes).unwrap();
            source.push(SourceFile { rel: rel.to_string(), size: 1, mtime: 1 });
        };
        // Covered by a named image; lyrics in a tag and in an .lrc.
        put("Good/01.flac", song("A", "1", ("LYRICS", "la")));
        put("Good/02.flac", song("B", "2", ("GENRE", "x")));
        put("Good/02.lrc", b"[00:01]la".to_vec());
        put("Good/Cover.jpg", b"x".to_vec());
        // Two scans and no front among them: no cover. The same song as Good's first.
        put("Bare/01.flac", song("a", "1", ("GENRE", "x")));
        put("Bare/back.jpg", b"x".to_vec());
        put("Bare/disc.jpg", b"x".to_vec());
        // A picture inside the file.
        let mut inside = song("C", "3", ("LYRICS", "la"));
        inside[42] &= 0x7f; // VORBIS_COMMENT is no longer the last block
        inside.extend_from_slice(&[0x80 | 6, 0, 0, 1, 0]);
        put("Inside/01.flac", inside);
        fs::write(
            lists.join("mix.m3u8"),
            "#EXTM3U\n../lib/Good/01.flac\nBare/01.flac\nGood/gone.flac\nhttp://radio.example/x.mp3\n",
        )
        .unwrap();
        let got = library_check(&d.join("lib"), &source, Some(&lists)).unwrap();
        let lines: Vec<String> = got.iter().map(Finding::line).collect();
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(
            lines,
            vec![
                "Bare: no cover",
                "the same song 2 times: Bare/01.flac, Good/01.flac",
                "mix.m3u8: names a file that is not there: Good/gone.flac",
                "Bare: no lyrics for 1 of 1 track",
            ]
        );
    }

    #[test]
    fn split_albums_missing_numbers_and_missing_tags_are_found() {
        let d = std::env::temp_dir().join(format!("flint-lint-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let t = |artist: &str, album_artist: &str, track: &str| {
            vec![
                ("ARTIST", artist),
                ("TITLE", "Song"),
                ("ALBUM", "Now 99"),
                ("ALBUMARTIST", album_artist),
                ("TRACKNUMBER", track),
            ]
            .into_iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<Vec<_>>()
        };
        let files = [
            // A compilation with no album artist: one album per guest.
            ("Now 99/01.flac", t("Blur", "", "1")),
            ("Now 99/02.flac", t("Pulp", "", "2")),
            // The same compilation tagged properly: one album, disc folders included.
            ("Best/CD1/01.flac", t("Blur", "Various Artists", "1")),
            ("Best/CD2/01.flac", t("Pulp", "Various Artists", "1/12")),
            // Numbers missing on one of two.
            ("Album/01.flac", t("Blur", "Blur", "1")),
            ("Album/02.flac", t("Blur", "Blur", "")),
            // A single file needs no number.
            ("Single/01.flac", t("Blur", "Blur", "")),
        ];
        let mut source = Vec::new();
        for (rel, fields) in &files {
            let p = d.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            let pairs: Vec<(&str, &str)> = fields.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
            fs::write(&p, flac(&pairs)).unwrap();
            source.push(SourceFile { rel: rel.to_string(), size: 1, mtime: 1 });
        }
        fs::write(d.join("Album/03.flac"), flac(&[("ALBUM", "Album")])).unwrap();
        source.push(SourceFile { rel: "Album/03.flac".into(), size: 1, mtime: 1 });
        // 44.1 kHz, two channels, 32 bits: rate in bytes 10-12, then channels-1 and bits-1.
        let mut wide = flac(&t("Blur", "Blur", "1").iter().map(|(k, v)| (k.as_str(), v.as_str())).collect::<Vec<_>>());
        wide[18..22].copy_from_slice(&[0x0a, 0xc4, 0x43, 0xf0]);
        fs::create_dir_all(d.join("Wide")).unwrap();
        fs::write(d.join("Wide/01.flac"), wide).unwrap();
        source.push(SourceFile { rel: "Wide/01.flac".into(), size: 1, mtime: 1 });
        source.push(SourceFile { rel: "Album/cover.jpg".into(), size: 1, mtime: 1 });
        let got = lint(&d, &source);
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(
            got,
            vec![
                Finding::NoTrackNumber { folder: "Album".into(), files: 1 },
                Finding::NoTags { file: "Album/03.flac".into() },
                Finding::Splits {
                    folder: "Now 99".into(),
                    albums: vec![("Now 99".into(), "Blur".into()), ("Now 99".into(), "Pulp".into())]
                },
                Finding::TooWide { file: "Wide/01.flac".into(), bits: 32 },
            ]
        );
        assert_eq!(got[2].line(), "Now 99: shows as 2 albums: \"Now 99\" by Blur, \"Now 99\" by Pulp");
    }

    /// The lines `flint lint` prints are what they were, and the rows are the same findings, worst
    /// first and by place.
    #[test]
    fn findings_are_lines_and_sorted_rows() {
        let s = String::from;
        let all = [
            Finding::NoLyrics { folder: s("b"), files: 1, of: 2 },
            Finding::NoCover { folder: s("z") },
            Finding::NoCover { folder: s("B") },
            Finding::Duplicate { files: vec![s("a/1.flac"), s("b/1.flac")] },
            Finding::NoTrackNumber { folder: s("a"), files: 2 },
            Finding::NoTags { file: s("a/x.mp3") },
            Finding::Splits { folder: s("c"), albums: vec![(s("A"), s("")), (s("B"), s("Y"))] },
            Finding::MissingFile { playlist: s("p.m3u"), line: s("gone.flac") },
            Finding::TooWide { file: s("w.flac"), bits: 32 },
        ];
        assert_eq!(
            all.each_ref().map(Finding::line),
            [
                "b: no lyrics for 1 of 2 tracks",
                "z: no cover",
                "B: no cover",
                "the same song 2 times: a/1.flac, b/1.flac",
                "a: 2 tracks with no number, so out of order",
                "a/x.mp3: no artist or title",
                "c: shows as 2 albums: \"A\" by no one, \"B\" by Y",
                "p.m3u: names a file that is not there: gone.flac",
                "w.flac: 32-bit, which the player cannot play; Flint copies it as 24-bit when FFmpeg is installed",
            ]
        );
        assert_eq!(
            table(&[Finding::NoCover { folder: s("a\tb\nc") }, Finding::TooWide { file: s("w"), bits: 32 }]),
            format!("Over 24-bit\tw\t{}\nNo cover\ta b c\tno cover\n", all[8].note().what)
        );
        let rows = notes(&all);
        let order: Vec<(&str, &str)> = rows.iter().map(|n| (KINDS[n.kind], n.place.as_str())).collect();
        assert_eq!(
            order,
            [
                ("Over 24-bit", "w.flac"),
                ("Missing file", "p.m3u"),
                ("Split album", "c"),
                ("No tags", "a/x.mp3"),
                ("No numbers", "a"),
                ("Duplicate", "a/1.flac"),
                ("No cover", "B"),
                ("No cover", "z"),
                ("No lyrics", "b"),
            ]
        );
    }
}
