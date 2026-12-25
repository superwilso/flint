//! Planning a transfer: what goes on which volume, what to copy, what to sweep away.
//!
//! This is the part of the Python `Sony-sync` this replaces (`build_library_plan`, `build_copy_jobs`,
//! `iter_stale_*`), with the same rules:
//!
//! * An album is the folder that holds the audio ([`album_of`]), at any depth: `Album/`,
//!   `Artist/Album/`, a disc folder counted with its album. It is the unit that moves; never split.
//! * Albums that share a playlist are kept together on one volume, so no playlist spans two.
//! * An album already on a volume stays there if it still fits: a reshuffle would recopy gigabytes.
//! * Otherwise the album goes wherever leaves the most room, internal memory or card.
//! * Anything on a volume that the plan does not put there is stale. Flint sweeps what it wrote
//!   itself; anything else is listed, and removed only when the owner ticks it (audit F1).
//!
//! **The manifest** is what Flint adds. Sony-sync decides a file is up to date by comparing size and
//! mtime with the source; a SensMe-tagged copy is a few kilobytes larger than its source, so that test
//! would recopy every tagged track on every run, for ever. Each volume therefore carries
//! `flint-manifest.tsv`, recording for each copied file the source's size and mtime, the size the copy
//! ended up, and which analysis went into it. A file is up to date when the source still matches the
//! manifest, the copy on the device is still the size the manifest recorded, and the tag is the one
//! Flint would write now.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::cache::{clean, write_atomic};

pub const AUDIO_EXT: [&str; 6] = ["flac", "wav", "mp3", "m4a", "aac", "alac"];
pub const PLAYLIST_EXT: [&str; 2] = ["m3u", "m3u8"];
/// What travels WITH an album rather than being an album: cover art, and lyrics.
///
/// Sony's Music Center transfers artwork, and Cinder reads `.lrc` beside the track it belongs to —
/// neither reaches the player if only audio is copied, which is what Flint did until now. A sidecar
/// only travels with an ALBUM that holds music, so a library with a pictures folder in it does not
/// turn into a photo transfer.
///
/// **A sidecar is never swept.** The sweep's rule is "anything the plan does not put there", and
/// applying that to these would delete art and lyrics another tool put on the player — a
/// destructive change to make on someone's behalf. They are copied, never removed.
pub const SIDECAR_EXT: [&str; 4] = ["jpg", "jpeg", "png", "lrc"];
/// FAT and exFAT keep timestamps to two seconds, so a copy's mtime can read older than its source's.
pub const MTIME_TOLERANCE_SECONDS: i64 = 2;
/// Playlists another tool owns (likesync writes these); never swept.
pub const MANAGED_PLAYLISTS: [&str; 2] = ["liked songs.m3u8", "liked songs.m3u"];
pub const MANIFEST_NAME: &str = "flint-manifest.tsv";
/// Headroom left free on each volume, so a full filesystem never stops the player writing its own
/// database. Sony-sync keeps the same kind of margin. A volume filled to the last byte is also one
/// that cannot be tidied up afterwards.
pub const HEADROOM_BYTES: u64 = 512 * 1024 * 1024;

fn has_ext(rel: &str, exts: &[&str]) -> bool {
    rel.rsplit_once('.').is_some_and(|(_, e)| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// One file in the PC library, path relative to the library root, always with `/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFile {
    pub rel: String,
    pub size: u64,
    pub mtime: i64,
}

/// The album a file belongs to: the folder that holds it, or the one above a disc folder (`CD1`,
/// `Disc 2`), so the discs of one album move together. A file at the root is its own album.
///
/// Until 10-23 it was the top-level folder, which in an `Artist/Album` library made a whole
/// discography one unit: too big for either volume, it was skipped whole (audit E7).
// ponytail: disc folders by name only (cd/disc/disk + a number); a box set laid out some other
// way splits by folder, which still never splits a folder.
pub fn album_of(rel: &str) -> &str {
    let Some((dir, _)) = rel.rsplit_once('/') else { return rel };
    let (parent, last) = dir.rsplit_once('/').unwrap_or(("", dir));
    let l = last.to_ascii_lowercase();
    let disc = ["cd", "disc", "disk"].iter().any(|p| {
        l.strip_prefix(p).is_some_and(|n| {
            let n = n.trim_start_matches([' ', '-', '_']);
            !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())
        })
    });
    if disc && !parent.is_empty() {
        parent
    } else {
        dir
    }
}

impl SourceFile {
    /// The album this file moves with ([`album_of`]).
    pub fn folder(&self) -> &str {
        album_of(&self.rel)
    }

    /// Cover art or lyrics travelling with an album — see [`SIDECAR_EXT`].
    pub fn is_sidecar(&self) -> bool {
        has_ext(&self.rel, &SIDECAR_EXT)
    }
}

/// Is this device-relative path a sidecar? The same question as [`SourceFile::is_sidecar`], for a
/// path that came off the player rather than out of the library.
pub fn is_sidecar_path(rel: &str) -> bool {
    has_ext(rel, &SIDECAR_EXT)
}

/// A destination: the Walkman's internal memory, or its card.
#[derive(Clone, Debug)]
pub struct Volume {
    pub name: String,
    pub root: PathBuf,
    /// How many bytes of music this volume may hold.
    pub budget_bytes: u64,
}

/// What is on a volume now.
#[derive(Clone, Debug, Default)]
pub struct DeviceScan {
    /// Relative path -> (size, mtime).
    pub files: HashMap<String, (u64, i64)>,
    pub playlists: BTreeSet<String>,
    /// Flint's own temporary files (`.name.flint-partial`) that a pulled cable or a killed run
    /// left behind. A copy that fails removes its own; these are the ones nothing was alive to
    /// remove. They are hidden by their leading dot and hold the space they took, so the plan
    /// sweeps them.
    pub partials: Vec<String>,
    /// Folders the volume would not list because a name in them makes a path too long — Windows'
    /// Wi-Fi drive (WebDAV) stops at 260 characters where USB does not. Nothing in them is copied
    /// or removed.
    pub unlisted: Vec<String>,
}

/// The suffix of the temporary name every copy is written under before its rename.
pub const PARTIAL_SUFFIX: &str = ".flint-partial";

/// What Flint wrote to a volume last time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub source_size: u64,
    pub source_mtime: i64,
    /// Size of the copy Flint wrote, tag included.
    pub copy_size: u64,
    /// Which analysis went into the copy: the cache's content key, or empty for an untagged copy.
    pub tag: String,
}

#[derive(Clone, Debug, Default)]
pub struct Manifest {
    pub records: BTreeMap<String, Record>,
}

impl Manifest {
    pub fn path(volume_root: &Path) -> PathBuf {
        volume_root.join(MANIFEST_NAME)
    }

    /// [`Manifest::read`], with an unreadable one taken as empty. Only for asking about a volume:
    /// a plan uses `read`, because what it saves replaces the file.
    pub fn load(volume_root: &Path) -> Manifest {
        Manifest::read(volume_root).unwrap_or_default()
    }

    /// Read a volume's manifest. A missing one is empty; one that is there but cannot be read is
    /// an error. A damaged line costs that record only.
    pub fn read(volume_root: &Path) -> io::Result<Manifest> {
        let mut m = Manifest::default();
        let bytes = match fs::read(Manifest::path(volume_root)) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(m),
            Err(e) => return Err(e),
        };
        let text = String::from_utf8_lossy(&bytes);
        for line in text.lines().skip(1) {
            let f: Vec<&str> = line.splitn(5, '\t').collect();
            if f.len() != 5 {
                continue;
            }
            let (Ok(source_size), Ok(source_mtime), Ok(copy_size)) = (f[1].parse(), f[2].parse(), f[3].parse()) else {
                continue;
            };
            m.records.insert(f[0].to_string(), Record { source_size, source_mtime, copy_size, tag: f[4].to_string() });
        }
        Ok(m)
    }

    pub fn save(&self, volume_root: &Path) -> io::Result<()> {
        let mut out = String::from("# flint manifest\tsource_size\tsource_mtime\tcopy_size\ttag\n");
        for (rel, r) in &self.records {
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\n",
                clean(rel),
                r.source_size,
                r.source_mtime,
                r.copy_size,
                clean(&r.tag)
            ));
        }
        write_atomic(&Manifest::path(volume_root), out.as_bytes())
    }

    /// Is the copy on the device still the one this source and this tag produce?
    fn up_to_date(&self, rel: &str, source: &SourceFile, tag: &str, on_device: Option<(u64, i64)>) -> bool {
        let Some(r) = self.records.get(rel) else { return false };
        let Some((size, _)) = on_device else { return false };
        r.source_size == source.size
            && source.mtime <= r.source_mtime + MTIME_TOLERANCE_SECONDS
            && r.copy_size == size
            // No tag wanted (SensMe switched off, or a track with no analysis yet) is met by a
            // copy that has one: the audio is the same, and recopying it would only take the tag
            // off. Without this, turning SensMe off planned a recopy of the whole library.
            && (tag.is_empty() || r.tag == tag)
    }
}

/// One file to copy, and what will go into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copy {
    pub rel: String,
    /// Index into the volumes given to [`plan`].
    pub volume: usize,
    pub source_size: u64,
    pub source_mtime: i64,
    /// The analysis to tag the copy with, or empty to copy the file as it is.
    pub tag: String,
    /// Bytes this copy adds to the volume (the whole file, less whatever it replaces).
    pub extra_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// Album folder -> volume index.
    pub assignments: BTreeMap<String, usize>,
    pub copies: Vec<Copy>,
    /// Files on a volume the plan does not want, that Flint wrote: (volume index, relative path).
    pub stale_files: Vec<(usize, String)>,
    pub stale_playlists: Vec<(usize, String)>,
    /// Files and playlists the plan does not want that Flint did not write ([`owned`]): Music
    /// Center's transfers, drag-and-drop, another tool's playlists. Kept unless [`Plan::also_remove`]
    /// picks them.
    pub foreign_files: Vec<(usize, String)>,
    pub foreign_playlists: Vec<(usize, String)>,
    /// Playlist name -> (volume index, its tracks' relative paths).
    pub playlists: BTreeMap<String, (usize, Vec<String>)>,
    /// Albums that fit on no volume.
    pub skipped: Vec<String>,
    /// Songs stored once ([`crate::shared`]): `(volume of the kept file, also, keep)`.
    pub shared: Vec<(usize, String, String)>,
    /// Each volume's [`crate::shared::LIST_NAME`] that has to change: the new body, or `None` to
    /// remove it. Written after the copies.
    pub shared_lists: Vec<(usize, Option<String>)>,
    /// Files already where the plan would copy them, the same as the library's
    /// ([`crate::cache::same_file`]) but missing from the manifest: Sony-sync's copies, or a Flint
    /// whose manifest was lost. The apply writes them into the manifest instead of copying them
    /// again ([`prepare`]).
    pub kept: Vec<(usize, String, Record)>,
}

impl Plan {
    pub fn bytes_to_copy(&self, volume: usize) -> u64 {
        self.copies.iter().filter(|c| c.volume == volume).map(|c| c.extra_bytes).sum()
    }

    /// Sweep the foreign files and playlists `pick` names as well: `pick(volume, name)` is asked
    /// with each playlist's name, and with each file's top-level folder (the file's own name at
    /// the root), so a folder is ticked as one.
    pub fn also_remove(&mut self, pick: impl Fn(usize, &str) -> bool) {
        let (take, keep) = self.foreign_files.drain(..).partition(|(v, rel)| pick(*v, top_folder(rel)));
        self.foreign_files = keep;
        self.stale_files.extend::<Vec<_>>(take);
        let (take, keep) = self.foreign_playlists.drain(..).partition(|(v, name)| pick(*v, name));
        self.foreign_playlists = keep;
        self.stale_playlists.extend::<Vec<_>>(take);
        self.stale_files.sort();
        self.stale_playlists.sort();
    }
}

/// One thing on the player Flint did not write, as the owner ticks it: a top-level folder (or a
/// file at the root), or a playlist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Foreign {
    pub volume: usize,
    pub name: String,
    /// Files in the folder; 1 for a playlist or a file at the root.
    pub files: usize,
    pub playlist: bool,
}

impl Plan {
    /// The foreign files by folder, then the foreign playlists: what [`Plan::also_remove`] picks from.
    pub fn foreign(&self) -> Vec<Foreign> {
        let mut out: Vec<Foreign> = Vec::new();
        for (v, rel) in &self.foreign_files {
            let name = top_folder(rel);
            match out.last_mut() {
                Some(f) if f.volume == *v && f.name == name => f.files += 1,
                _ => out.push(Foreign { volume: *v, name: name.to_string(), files: 1, playlist: false }),
            }
        }
        out.extend(self.foreign_playlists.iter().map(|(v, name)| Foreign {
            volume: *v,
            name: name.clone(),
            files: 1,
            playlist: true,
        }));
        out
    }
}

/// The folder a volume-relative path sits in at the top, or the file's own name at the root.
pub fn top_folder(rel: &str) -> &str {
    rel.split_once('/').map_or(rel, |(f, _)| f)
}

/// Did Flint put `rel` on this volume? Its manifest names it, or it is a path the library has: a
/// copy of the library's own track (from Sony-sync or a Flint before the manifest), which the plan
/// replaces or moves with nothing lost. Everything else is someone else's to remove.
fn owned(manifest: Option<&Manifest>, in_library: &HashSet<&str>, rel: &str) -> bool {
    manifest.is_some_and(|m| m.records.contains_key(rel)) || in_library.contains(rel)
}

/// An album, or a set of albums a playlist ties together.
#[derive(Debug)]
struct Group {
    folders: BTreeSet<String>,
    playlists: BTreeSet<String>,
    size_bytes: u64,
}

/// Union-find over album folders: two folders in the same playlist end up in the same group.
fn group_folders(sizes: &BTreeMap<String, u64>, playlist_folders: &BTreeMap<String, BTreeSet<String>>) -> Vec<Group> {
    let mut parent: HashMap<&str, &str> = sizes.keys().map(|f| (f.as_str(), f.as_str())).collect();
    fn find<'a>(parent: &mut HashMap<&'a str, &'a str>, f: &'a str) -> &'a str {
        let mut root = f;
        while parent[root] != root {
            root = parent[root];
        }
        let mut cur = f;
        while parent[cur] != root {
            let next = parent[cur];
            parent.insert(cur, root);
            cur = next;
        }
        root
    }
    for folders in playlist_folders.values() {
        let mut it = folders.iter();
        let Some(first) = it.next() else { continue };
        for f in it {
            let (a, b) = (find(&mut parent, first), find(&mut parent, f));
            if a != b {
                parent.insert(b, a);
            }
        }
    }
    let mut by_root: BTreeMap<&str, (BTreeSet<String>, BTreeSet<String>, u64)> = BTreeMap::new();
    for (folder, size) in sizes {
        let root = find(&mut parent, folder);
        let e = by_root.entry(root).or_default();
        e.0.insert(folder.clone());
        e.2 += size;
    }
    for (name, folders) in playlist_folders {
        let Some(first) = folders.iter().next() else { continue };
        let root = find(&mut parent, first);
        if let Some(e) = by_root.get_mut(root) {
            e.1.insert(name.clone());
        }
    }
    let mut groups: Vec<Group> = by_root
        .into_values()
        .map(|(folders, playlists, size_bytes)| Group { folders, playlists, size_bytes })
        .collect();
    // Playlist-tied groups first, then the largest, so the big decisions are made while there is room.
    groups.sort_by(|a, b| {
        b.playlists
            .len()
            .cmp(&a.playlists.len())
            .then(b.size_bytes.cmp(&a.size_bytes))
            .then_with(|| a.folders.iter().next().cmp(&b.folders.iter().next()))
    });
    groups
}

/// Bytes on a volume per album ([`album_of`]), counting only files inside a folder: what
/// [`preferred_volume`] asks of every group, built once per volume rather than by walking every
/// file on the volume for every group (which made planning quadratic — 36 s of CPU for 4,000
/// albums on one volume, run again for each volume and again on Copy).
fn bytes_by_folder(scan: &DeviceScan) -> HashMap<&str, u64> {
    let mut out: HashMap<&str, u64> = HashMap::new();
    for (rel, (size, _)) in &scan.files {
        if rel.contains('/') {
            *out.entry(album_of(rel)).or_default() += size;
        }
    }
    out
}

/// The volume this group is mostly on already, by the number of its folders there, then bytes.
fn preferred_volume(group: &Group, volumes: &[Volume], on_volume: &[HashMap<&str, u64>]) -> Option<usize> {
    let mut best: Option<(usize, usize, u64)> = None;
    for (i, _) in volumes.iter().enumerate() {
        let by_folder = on_volume.get(i)?;
        let mut files = 0;
        let mut bytes = 0;
        for folder in &group.folders {
            if let Some(b) = by_folder.get(folder.as_str()) {
                files += 1;
                bytes += b;
            }
        }
        if files > 0 && best.is_none_or(|(_, f, b)| (files, bytes) > (f, b)) {
            best = Some((i, files, bytes));
        }
    }
    best.map(|(i, _, _)| i)
}

fn choose_volume(group: &Group, volumes: &[Volume], used: &[u64], preferred: Option<usize>) -> Option<usize> {
    let fits = |i: usize| used[i] + group.size_bytes <= volumes[i].budget_bytes;
    if let Some(p) = preferred.filter(|&p| fits(p)) {
        return Some(p);
    }
    // Whichever is left with the most room; ties go to the earlier volume (internal memory first).
    // `max_by_key` alone returns the LAST of equal keys, which sent ties to the card — so the
    // index is part of the key, reversed.
    (0..volumes.len())
        .filter(|&i| fits(i))
        .max_by_key(|&i| (volumes[i].budget_bytes - (used[i] + group.size_bytes), std::cmp::Reverse(i)))
}

/// Everything the transfer will do. `tag_for` gives the analysis key for a track, or an empty string
/// to copy it untouched; `playlist_tracks` maps each playlist to the library-relative paths it names.
pub fn plan(
    source: &[SourceFile],
    volumes: &[Volume],
    scans: &[DeviceScan],
    manifests: &[Manifest],
    playlist_tracks: &BTreeMap<String, Vec<String>>,
    tag_for: impl Fn(&SourceFile) -> String,
) -> Plan {
    let mut files_by_folder: BTreeMap<String, Vec<&SourceFile>> = BTreeMap::new();
    let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
    // MUSIC decides what an album is. A sidecar rides with the album it sits in or under
    // (`Album/Scans/cover.jpg` goes with `Album`), so a folder of nothing but pictures is not an
    // album that fills a volume, and never reaches the device.
    let albums: BTreeSet<&str> = source.iter().filter(|f| !f.is_sidecar()).map(SourceFile::folder).collect();
    let unit = |f: &SourceFile| -> Option<String> {
        if !f.is_sidecar() {
            return Some(f.folder().to_string());
        }
        let mut dir = f.rel.as_str();
        while let Some((up, _)) = dir.rsplit_once('/') {
            if albums.contains(up) {
                return Some(up.to_string());
            }
            dir = up;
        }
        None
    };
    for f in source {
        let Some(album) = unit(f) else { continue };
        *sizes.entry(album.clone()).or_default() += f.size;
        files_by_folder.entry(album).or_default().push(f);
    }

    let mut playlist_folders: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (name, tracks) in playlist_tracks {
        let folders: BTreeSet<String> =
            tracks.iter().map(|t| album_of(t).to_string()).filter(|f| sizes.contains_key(f)).collect();
        if !folders.is_empty() {
            playlist_folders.insert(name.clone(), folders);
        }
    }

    let mut out = Plan::default();
    let mut used = vec![0u64; volumes.len()];
    let mut file_volume: HashMap<&str, usize> = HashMap::new();
    let on_volume: Vec<HashMap<&str, u64>> = scans.iter().map(bytes_by_folder).collect();

    for group in group_folders(&sizes, &playlist_folders) {
        let preferred = preferred_volume(&group, volumes, &on_volume);
        let Some(v) = choose_volume(&group, volumes, &used, preferred) else {
            out.skipped.extend(group.folders.iter().cloned());
            continue;
        };
        used[v] += group.size_bytes;
        for folder in &group.folders {
            out.assignments.insert(folder.clone(), v);
            for f in files_by_folder.get(folder).into_iter().flatten() {
                file_volume.insert(f.rel.as_str(), v);
                let tag = tag_for(f);
                let on_device = scans.get(v).and_then(|s| s.files.get(&f.rel)).copied();
                if manifests.get(v).is_some_and(|m| m.up_to_date(&f.rel, f, &tag, on_device)) {
                    continue;
                }
                let extra_bytes = f.size.saturating_sub(on_device.map_or(0, |(size, _)| size));
                out.copies.push(Copy {
                    rel: f.rel.clone(),
                    volume: v,
                    source_size: f.size,
                    source_mtime: f.mtime,
                    tag,
                    extra_bytes,
                });
            }
        }
        for name in &group.playlists {
            let tracks: Vec<String> = playlist_tracks
                .get(name)
                .into_iter()
                .flatten()
                .filter(|t| file_volume.get(t.as_str()) == Some(&v))
                .cloned()
                .collect();
            if !tracks.is_empty() {
                out.playlists.insert(name.clone(), (v, tracks));
            }
        }
    }

    // Anything on a volume that this plan does not put there, apart from Flint's own manifest.
    let in_library: HashSet<&str> = source.iter().map(|f| f.rel.as_str()).collect();
    for (v, scan) in scans.iter().enumerate() {
        let manifest = manifests.get(v);
        for rel in scan.files.keys() {
            if rel == MANIFEST_NAME {
                continue;
            }
            // Art and lyrics are copied, never removed: sweeping them would delete files another
            // tool — or the owner — put on the player, which is not a decision a sync should make.
            if is_sidecar_path(rel) {
                continue;
            }
            let folder = album_of(rel);
            match out.assignments.get(folder) {
                Some(&assigned) if assigned == v && file_volume.contains_key(rel.as_str()) => {}
                // An album that fit nowhere stays where it is rather than being deleted.
                None if out.skipped.iter().any(|s| s == folder) => {}
                _ if owned(manifest, &in_library, rel) => out.stale_files.push((v, rel.clone())),
                _ => out.foreign_files.push((v, rel.clone())),
            }
        }
        // Flint's own leftovers. Only ever names Flint itself writes, so this can never sweep
        // anything another tool put on the player.
        for rel in &scan.partials {
            out.stale_files.push((v, rel.clone()));
        }
        for name in &scan.playlists {
            let managed = MANAGED_PLAYLISTS.iter().any(|m| m.eq_ignore_ascii_case(name));
            let wanted = out.playlists.get(name).is_some_and(|(pv, _)| *pv == v);
            if !managed && !wanted {
                if manifest.is_some_and(|m| m.records.contains_key(name)) {
                    out.stale_playlists.push((v, name.clone()));
                } else {
                    out.foreign_playlists.push((v, name.clone()));
                }
            }
        }
    }
    out.stale_files.sort();
    out.stale_playlists.sort();
    out.foreign_files.sort();
    out.foreign_playlists.sort();
    out.copies.sort_by(|a, b| a.rel.cmp(&b.rel));
    out
}

/// Every audio file under `root`, as library-relative paths.
pub fn scan_library(root: &Path) -> io::Result<Vec<SourceFile>> {
    scan_tree(root, None)
}

/// Is `e` a path too long for this volume? (Windows' `ERROR_FILENAME_EXCED_RANGE`, `ENAMETOOLONG`.)
fn too_long(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::InvalidFilename || (cfg!(windows) && e.raw_os_error() == Some(206))
}

/// [`scan_library`], for a volume when `device` is given: Flint's leftover temporary files go into
/// its `partials` (one walk either way, because over USB the walk is the slow part), and a folder
/// whose path is too long to list goes into its `unlisted` instead of failing the scan. A library
/// folder is never skipped: its songs would then look removed and their copies be deleted.
fn scan_tree(root: &Path, mut device: Option<&mut DeviceScan>) -> io::Result<Vec<SourceFile>> {
    let mut out = Vec::new();
    let mut stack = vec![(root.to_path_buf(), String::new())];
    let mut partials = Vec::new();
    while let Some((dir, prefix)) = stack.pop() {
        // A folder is read whole or not at all: on Windows a file's size is read by opening it,
        // so a long name fails there, after the folder itself listed fine.
        let mark = (out.len(), stack.len(), partials.len());
        match read_folder(&dir, &prefix, device.is_some(), &mut out, &mut stack, &mut partials) {
            Err(e) if !prefix.is_empty() && too_long(&e) && device.is_some() => {
                out.truncate(mark.0);
                stack.truncate(mark.1);
                partials.truncate(mark.2);
                device.as_deref_mut().unwrap().unlisted.push(prefix);
            }
            r => r?,
        }
    }
    if let Some(d) = device {
        d.partials.extend(partials);
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

/// One folder of [`scan_tree`]: its music into `out`, its folders onto `stack`.
fn read_folder(
    dir: &Path,
    prefix: &str,
    device: bool,
    out: &mut Vec<SourceFile>,
    stack: &mut Vec<(PathBuf, String)>,
    partials: &mut Vec<String>,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        if name.starts_with('.') {
            if device && name.ends_with(PARTIAL_SUFFIX) && entry.file_type()?.is_file() {
                partials.push(rel);
            }
            continue;
        }
        let ft = entry.file_type()?;
        if ft.is_dir() {
            stack.push((entry.path(), rel));
        } else if ft.is_file() && (has_ext(&rel, &AUDIO_EXT) || has_ext(&rel, &SIDECAR_EXT)) {
            let meta = entry.metadata()?;
            let mtime = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs() as i64);
            out.push(SourceFile { rel, size: meta.len(), mtime });
        }
    }
    Ok(())
}

/// What is on a volume: its audio files, and the playlists at its root.
pub fn scan_volume(root: &Path) -> io::Result<DeviceScan> {
    let mut scan = DeviceScan::default();
    for f in scan_tree(root, Some(&mut scan))? {
        scan.files.insert(f.rel, (f.size, f.mtime));
    }
    scan.partials.sort();
    scan.unlisted.sort();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_file() && has_ext(&name, &PLAYLIST_EXT) {
            scan.playlists.insert(name);
        }
    }
    Ok(scan)
}

/// The track paths in a MusicBee `.mbp` playlist, in order.
///
/// The format is MusicBee's own and undocumented; this is read off real files (MusicBee 3.x,
/// 2026-10): each track is `FF FF FF FF`, then a .NET length-prefixed UTF-8 string (7-bit varint
/// length) holding the file's full path. The first track has the playlist's 32-bit track count
/// between the marker and the string. Anything after a marker that is not a path to a music file
/// (header fields, the trailer) is passed over.
fn mbp_tracks(bytes: &[u8]) -> Vec<String> {
    let string_at = |mut i: usize| -> Option<String> {
        let (mut len, mut shift) = (0usize, 0u32);
        loop {
            let b = *bytes.get(i)?;
            i += 1;
            len |= usize::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 {
                break;
            }
            if shift > 28 {
                return None;
            }
        }
        let s = std::str::from_utf8(bytes.get(i..i.checked_add(len)?)?).ok()?;
        has_ext(s, &AUDIO_EXT).then(|| s.to_string())
    };
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(at) = bytes[i..].windows(4).position(|w| w == [0xff; 4]) {
        i += at + 4;
        if let Some(path) = string_at(i).or_else(|| string_at(i + 4)) {
            out.push(path);
        }
    }
    out
}

/// Read a folder of `.m3u`/`.m3u8` files, and MusicBee's `.mbp`, into the map [`plan`] wants:
/// playlist name -> the library-relative paths it names. A `.mbp` goes to the player as an
/// `.m3u8` of the same name; where both exist in the folder, the `.m3u8` is the one used.
///
/// Lines that do not resolve to a file inside `library` are dropped rather than failing the read:
/// a playlist exported from another tool routinely names tracks that are not in this library, and
/// refusing the whole file over one of them would make the feature unusable. A playlist that ends
/// up naming nothing is not returned at all.
///
/// A relative line means what M3U says, relative to the playlist's own folder; one that names
/// nothing there is tried against the library, as before. A file that is not UTF-8 is read as
/// Windows-1252, the code page an `.m3u` written on Windows is in.
pub fn read_playlists(dir: &Path, library: &Path) -> io::Result<BTreeMap<String, Vec<String>>> {
    let mut out = BTreeMap::new();
    let library = fs::canonicalize(library).unwrap_or_else(|_| library.to_path_buf());
    let here = fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let mbp = has_ext(&name, &["mbp"]);
        if !mbp && !has_ext(&name, &PLAYLIST_EXT) {
            continue;
        }
        let lines = playlist_lines(&entry.path()).map_err(|e| io::Error::new(e.kind(), format!("{name}: {e}")))?;
        let name = if mbp { format!("{}.m3u8", &name[..name.len() - 4]) } else { name };
        if mbp && out.contains_key(&name) {
            continue;
        }
        let mut tracks = Vec::new();
        for line in &lines {
            let candidate = Path::new(line);
            let full = if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                fs::canonicalize(here.join(candidate)).unwrap_or_else(|_| library.join(candidate))
            };
            let full = fs::canonicalize(&full).unwrap_or(full);
            if let Ok(rel) = full.strip_prefix(&library) {
                tracks.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
        if !tracks.is_empty() {
            out.insert(name, tracks);
        }
    }
    Ok(out)
}

/// The paths a playlist file names, as written: comments and blank lines left out.
pub(crate) fn playlist_lines(path: &Path) -> io::Result<Vec<String>> {
    let bytes = fs::read(path)?;
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(if has_ext(&name, &["mbp"]) {
        mbp_tracks(&bytes)
    } else {
        let text = String::from_utf8(bytes).unwrap_or_else(|e| cp1252(e.as_bytes()));
        // A byte order mark is not part of the first line's path.
        text.trim_start_matches('\u{feff}')
            .lines()
            .map(|l| l.trim().trim_matches('"').to_string())
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect()
    })
}

/// The folder on a volume that a sync mirrors into, and sweeps.
///
/// A Walkman keeps its music in `MUSIC`, and a person points Flint at the drive (`E:\`). Mirroring
/// into the drive itself put the albums beside `MUSIC`, where the player's scanner does not look,
/// and planned to delete everything inside it (audit F1; it happened to the owner on 2026-10-08).
/// So a volume that has a `MUSIC` folder is synced into that folder.
///
/// Two cases keep the folder as given: one with no `MUSIC` in it (any plain folder, or `E:\MUSIC`
/// itself), and one where an earlier Flint already mirrored into it and left a manifest that
/// names files. Moving that music is the owner's decision, not a side effect of an upgrade.
// ponytail: a drive with no MUSIC folder yet is synced at its root. The player makes the folder
// on any card it mounts; create it here if a card straight from the PC turns out to be common.
pub fn sync_root(volume: &Path) -> PathBuf {
    // An unreadable manifest stays where it is looked for, so the plan stops on it.
    if !Manifest::read(volume).is_ok_and(|m| m.records.is_empty()) {
        return volume.to_path_buf();
    }
    ["MUSIC", "Music"].iter().map(|name| volume.join(name)).find(|p| p.is_dir()).unwrap_or_else(|| volume.to_path_buf())
}

/// What a sync was asked for: the command line's flags and the window's settings, one set of fields.
pub struct Request<'a> {
    pub library: &'a Path,
    pub volumes: &'a [PathBuf],
    /// A size for each volume in GB, in place of what it has free. `None` (or a short list) means
    /// measure it.
    pub budget_gb: &'a [Option<f64>],
    pub playlists: Option<&'a Path>,
    pub sensme: bool,
    /// Cover art and lyrics travel with their albums ([`SIDECAR_EXT`]).
    pub extras: bool,
    /// Songs the owner said to store once ([`crate::shared::Answers::confirmed`]).
    pub shared: &'a [crate::shared::Pair],
}

/// A plan ready to show, or to hand to [`crate::apply::apply`].
pub struct Prepared {
    pub plan: Plan,
    pub volumes: Vec<Volume>,
    pub manifests: Vec<Manifest>,
    /// The bytes of music each volume holds now that Flint owns ([`owned`]): the room it may reuse.
    pub on_device: Vec<u64>,
    /// Playlists the apply would write ([`crate::apply::playlists_to_write`]).
    pub pending_playlists: usize,
    /// Copies that will carry a SensMe tag.
    pub tagged: usize,
}

impl Prepared {
    /// What the plan copies and removes, and where, as one number. Show keeps it and Copy compares
    /// it, so a library or player that changed in between cannot remove files nobody was shown.
    pub fn key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for c in &self.plan.copies {
            (c.volume, &c.rel).hash(&mut h);
        }
        self.plan.stale_files.hash(&mut h);
        self.plan.stale_playlists.hash(&mut h);
        self.plan.foreign_files.hash(&mut h);
        self.plan.foreign_playlists.hash(&mut h);
        self.plan.shared.hash(&mut h);
        h.finish()
    }

    /// Nothing to copy, remove or write: the player already matches.
    pub fn is_empty(&self) -> bool {
        self.plan.copies.is_empty()
            && self.plan.stale_files.is_empty()
            && self.plan.stale_playlists.is_empty()
            && self.plan.shared_lists.is_empty()
            && self.plan.kept.is_empty()
            && self.pending_playlists == 0
    }
}

/// What [`prepare`] reports on the way, for each front end to word as it likes.
pub enum Note<'a> {
    Library {
        files: usize,
        bytes: u64,
    },
    /// SensMe analysis found already inside `tracks` files, and the unread bytes left behind.
    Adopted {
        tracks: usize,
        saved: u64,
    },
    AdoptFailed(String),
    Volume {
        index: usize,
        root: &'a Path,
        on_device: u64,
        files: usize,
        budget: u64,
    },
    Playlists(usize),
    /// A folder a volume would not list (see [`DeviceScan::unlisted`]); left as it is.
    Unlisted(&'a str),
}

/// Read the library and the volumes and make the plan. The one copy of this for the command line
/// and the window: the plan a copy carries out is the plan that was shown.
pub fn prepare(
    req: &Request,
    analysis: &mut crate::cache::Cache,
    note: &mut dyn FnMut(Note),
) -> Result<Prepared, String> {
    let lib = req.library;
    let mut source = scan_library(lib).map_err(|e| format!("{}: {e}", lib.display()))?;
    if !req.extras {
        source.retain(|f| !f.is_sidecar());
    }
    // Songs stored once: the `also` file is not copied. A pair counts while both files are still in
    // the library, each `also` once, and never a file another pair keeps.
    let mut pairs: Vec<crate::shared::Pair> = {
        let have: HashSet<&str> = source.iter().map(|f| f.rel.as_str()).collect();
        let kept: HashSet<&str> = req.shared.iter().map(|p| p.keep.as_str()).collect();
        let mut seen = HashSet::new();
        req.shared
            .iter()
            .filter(|p| p.keep != p.also && have.contains(p.keep.as_str()) && have.contains(p.also.as_str()))
            .filter(|p| !kept.contains(p.also.as_str()) && seen.insert(p.also.clone()))
            .cloned()
            .collect()
    };
    let also_of = |pairs: &[crate::shared::Pair]| -> HashMap<String, String> {
        pairs.iter().map(|p| (p.also.clone(), p.keep.clone())).collect()
    };
    // A copy of an `also` already on the player is the library's own, so Flint's to remove.
    let in_library_before: HashSet<String> = source.iter().map(|f| f.rel.clone()).collect();
    let (mut alsos, kept): (Vec<_>, Vec<_>) = source.into_iter().partition(|f| also_of(&pairs).contains_key(&f.rel));
    let mut source = kept;
    note(Note::Library { files: source.len(), bytes: source.iter().map(|f| f.size).sum() });
    let full = |f: &SourceFile| lib.join(f.rel.replace('/', std::path::MAIN_SEPARATOR_STR));

    // Analysis already inside the files (Music Center's tags): taken before the plan decides which
    // copies can carry one, for a library that never ran `flint scan`.
    if req.sensme {
        let paths: Vec<PathBuf> = source.iter().map(full).collect();
        match crate::musiccenter::adopt_all(&paths, analysis, |_| {}) {
            Ok((0, _)) => {}
            Ok((tracks, saved)) => {
                analysis.save().map_err(|e| e.to_string())?;
                note(Note::Adopted { tracks, saved });
            }
            Err(e) => note(Note::AdoptFailed(e.to_string())),
        }
    }

    let mut volumes = Vec::new();
    let mut scans = Vec::new();
    let mut manifests = Vec::new();
    let mut on_device = Vec::new();
    let in_library: HashSet<&str> = in_library_before.iter().map(String::as_str).collect();
    for (index, root) in req.volumes.iter().enumerate() {
        let root = &sync_root(root);
        let scan = scan_volume(root).map_err(|e| format!("{}: {e}", root.display()))?;
        let manifest = Manifest::read(root).map_err(|e| format!("{}: {e}", Manifest::path(root).display()))?;
        // Only what Flint owns is room it may reuse: a file it did not write stays unless ticked,
        // and one ticked now frees its space for the next sync, not this one.
        let held: u64 = scan
            .files
            .iter()
            .filter(|(rel, _)| owned(Some(&manifest), &in_library, rel))
            .map(|(_, (size, _))| size)
            .sum();
        // What this volume may hold: whatever is free now, plus what Flint's music already
        // occupies, less the headroom — unless a size was given.
        let budget = match req.budget_gb.get(index).copied().flatten() {
            Some(gb) => (gb * 1024.0 * 1024.0 * 1024.0) as u64,
            None => match crate::space::free_bytes(root) {
                Some(free) => (free + held).saturating_sub(HEADROOM_BYTES),
                None => {
                    return Err(format!(
                        "could not read the free space on {} — is the player still connected? \
                         (a size can be given instead)",
                        root.display()
                    ))
                }
            },
        };
        note(Note::Volume { index, root, on_device: held, files: scan.files.len(), budget });
        volumes.push(Volume { name: root.display().to_string(), root: root.clone(), budget_bytes: budget });
        manifests.push(manifest);
        scans.push(scan);
        on_device.push(held);
    }

    // A folder the player would not list is left exactly as it is: its songs are not planned at
    // all, so nothing is copied into it or removed from it.
    let unlisted: Vec<String> = scans.iter().flat_map(|s| s.unlisted.iter().map(|d| format!("{d}/"))).collect();
    for d in &unlisted {
        note(Note::Unlisted(d.trim_end_matches('/')));
    }
    source.retain(|f| !unlisted.iter().any(|d| f.rel.starts_with(d.as_str())));

    let as_read = match req.playlists {
        Some(dir) => read_playlists(dir, lib).map_err(|e| format!("{}: {e}", dir.display()))?,
        None => BTreeMap::new(),
    };
    // A playlist naming an `also` names the file that is there; Sony's player reads it too.
    let named = |pairs: &[crate::shared::Pair]| {
        let also_of = also_of(pairs);
        let mut playlists = as_read.clone();
        for tracks in playlists.values_mut() {
            for t in tracks.iter_mut() {
                if let Some(keep) = also_of.get(t.as_str()) {
                    t.clone_from(keep);
                }
            }
        }
        playlists
    };
    let playlists = named(&pairs);
    if !playlists.is_empty() {
        note(Note::Playlists(playlists.len()));
    }

    // A track is tagged when the analysis cache holds its result; `flint scan` fills it.
    let tag_for = |f: &SourceFile| {
        if req.sensme {
            analysis.cached_key(&full(f)).unwrap_or_default()
        } else {
            String::new()
        }
    };
    let mut plan = plan(&source, &volumes, &scans, &manifests, &playlists, tag_for);
    // A kept file whose album fits on no volume cannot stand in for the other album's copy: those
    // pairs end here, and the plan is made again with the other copies back in.
    let unplaced: HashSet<String> =
        pairs.iter().filter(|p| !plan.assignments.contains_key(album_of(&p.keep))).map(|p| p.also.clone()).collect();
    if !unplaced.is_empty() {
        pairs.retain(|p| !unplaced.contains(&p.also));
        source.extend(alsos.drain(..).filter(|f| unplaced.contains(&f.rel)));
        plan = self::plan(&source, &volumes, &scans, &manifests, &named(&pairs), tag_for);
    }
    // Already there: kept rather than copied again. Only a copy that carries no analysis, since
    // adding one rewrites the file anyway.
    // ponytail: same path only; a file the library has under another path (Music Center's layout)
    // is still copied, and moving it into place instead is the next step.
    for c in std::mem::take(&mut plan.copies) {
        let on_device = scans[c.volume].files.get(&c.rel).map(|&(size, _)| size);
        let src = lib.join(c.rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let dev = volumes[c.volume].root.join(c.rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let keep = c.tag.is_empty()
            && on_device.is_some()
            && !manifests[c.volume].records.contains_key(&c.rel)
            && crate::cache::same_file(&src, &dev).unwrap_or(false);
        match on_device.filter(|_| keep) {
            Some(copy_size) => plan.kept.push((
                c.volume,
                c.rel,
                Record { source_size: c.source_size, source_mtime: c.source_mtime, copy_size, tag: String::new() },
            )),
            None => plan.copies.push(c),
        }
    }
    let (theirs, ours): (Vec<_>, Vec<_>) =
        std::mem::take(&mut plan.foreign_files).into_iter().partition(|(_, rel)| !in_library_before.contains(rel));
    plan.foreign_files = theirs;
    plan.stale_files.extend(ours);
    plan.stale_files.sort();
    for p in &pairs {
        if let Some(&v) = plan.assignments.get(album_of(&p.keep)) {
            plan.shared.push((v, p.also.clone(), p.keep.clone()));
        }
    }
    for (v, volume) in volumes.iter().enumerate() {
        let entries: Vec<(String, String, crate::tags::Tags)> = plan
            .shared
            .iter()
            .filter(|(sv, _, _)| *sv == v)
            .map(|(_, also, keep)| {
                let tags = crate::tags::read(&lib.join(also.replace('/', std::path::MAIN_SEPARATOR_STR)));
                (also.clone(), keep.clone(), tags.unwrap_or_default())
            })
            .collect();
        let path = volume.root.join(crate::shared::LIST_NAME);
        let on_device = fs::read_to_string(&path).ok();
        let want = (!entries.is_empty()).then(|| crate::shared::list_body(&entries));
        if want != on_device {
            plan.shared_lists.push((v, want));
        }
    }
    let tagged = plan.copies.iter().filter(|c| !c.tag.is_empty()).count();
    let pending_playlists = crate::apply::playlists_to_write(&plan, &volumes).len();
    Ok(Prepared { plan, volumes, manifests, on_device, pending_playlists, tagged })
}

/// Windows-1252 to text: ASCII and Latin-1 as themselves, 0x80–0x9F through the table, and the
/// five bytes the code page leaves undefined as U+FFFD.
fn cp1252(bytes: &[u8]) -> String {
    const HIGH: [char; 32] = [
        '€', '\u{fffd}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{fffd}', 'Ž', '\u{fffd}',
        '\u{fffd}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{fffd}', 'ž', 'Ÿ',
    ];
    bytes.iter().map(|&b| if (0x80..0xa0).contains(&b) { HIGH[usize::from(b - 0x80)] } else { char::from(b) }).collect()
}

/// The address a Cinder player shows under Wi-Fi ▸ Options ▸ Share the drive,
/// `http://192.168.1.50:8081/k3v9x2mq(-sd)`, as the folders Windows reaches it at with no drive
/// letter mapped: `\\192.168.1.50@8081\k3v9x2mq`, and for `(-sd)` the SD card's `…-sd` too.
/// Anything that is not an `http://` address is one folder, as given.
pub fn player_shares(arg: &str) -> Result<Vec<PathBuf>, String> {
    let Some(unc) = share_folders(arg) else { return Ok(vec![arg.into()]) };
    if !cfg!(windows) {
        return Err(format!(
            "{arg}: connect to the player's share first (davfs2 on Linux, Finder ▸ Connect to Server \
             on macOS) and give the folder it appears at"
        ));
    }
    Ok(unc.into_iter().map(PathBuf::from).collect())
}

fn share_folders(arg: &str) -> Option<Vec<String>> {
    let rest = arg.strip_prefix("http://")?;
    let (rest, sd) = rest.strip_suffix("(-sd)").map_or((rest, false), |r| (r, true));
    let (host, code) = rest.trim_end_matches('/').split_once('/')?;
    let unc = format!(r"\\{}\{}", host.replace(':', "@"), code.replace('/', r"\"));
    Some(if sd { vec![unc.clone(), format!("{unc}-sd")] } else { vec![unc] })
}

#[cfg(test)]
mod tests {
    /// The address as the player's screen shows it, with and without the card; a folder is left be.
    #[test]
    fn a_players_wifi_address_is_its_share_folders() {
        assert_eq!(
            super::share_folders("http://192.168.1.50:8081/k3v9x2mq(-sd)").unwrap(),
            [r"\\192.168.1.50@8081\k3v9x2mq", r"\\192.168.1.50@8081\k3v9x2mq-sd"]
        );
        assert_eq!(super::share_folders("http://10.0.0.5:8081/abc/").unwrap(), [r"\\10.0.0.5@8081\abc"]);
        assert_eq!(super::share_folders("E:/"), None);
        assert_eq!(super::player_shares("E:/").unwrap(), [PathBuf::from("E:/")]);
    }

    use super::*;

    fn src(rel: &str, size: u64) -> SourceFile {
        SourceFile { rel: rel.into(), size, mtime: 1000 }
    }

    fn volumes(internal: u64, card: u64) -> Vec<Volume> {
        vec![
            Volume { name: "internal".into(), root: PathBuf::from("/int"), budget_bytes: internal },
            Volume { name: "card".into(), root: PathBuf::from("/sd"), budget_bytes: card },
        ]
    }

    fn no_tags(_: &SourceFile) -> String {
        String::new()
    }

    #[test]
    fn a_playlist_keeps_its_albums_on_one_volume() {
        let source = vec![src("A/1.flac", 10), src("B/1.flac", 10), src("C/1.flac", 10)];
        let mut playlists = BTreeMap::new();
        playlists.insert("mix.m3u8".to_string(), vec!["A/1.flac".to_string(), "C/1.flac".to_string()]);
        let p =
            plan(&source, &volumes(20, 20), &[DeviceScan::default(), DeviceScan::default()], &[], &playlists, no_tags);
        assert_eq!(p.assignments["A"], p.assignments["C"], "a playlist was split");
        assert_ne!(p.assignments["A"], p.assignments["B"], "B should go where there is room");
        let (v, tracks) = &p.playlists["mix.m3u8"];
        assert_eq!(*v, p.assignments["A"]);
        assert_eq!(tracks, &["A/1.flac".to_string(), "C/1.flac".to_string()]);
        assert!(p.skipped.is_empty());
    }

    #[test]
    fn an_album_already_on_the_card_stays_there() {
        let source = vec![src("A/1.flac", 10)];
        let mut card = DeviceScan::default();
        card.files.insert("A/1.flac".into(), (10, 1000));
        let p = plan(&source, &volumes(100, 100), &[DeviceScan::default(), card], &[], &BTreeMap::new(), no_tags);
        assert_eq!(p.assignments["A"], 1, "it should not be moved to internal memory");
        // Without a manifest the copy is made again; nothing is deleted.
        assert_eq!(p.copies.len(), 1);
        assert!(p.stale_files.is_empty());
    }

    #[test]
    fn the_manifest_stops_a_tagged_copy_being_copied_again() {
        let source = vec![src("A/1.flac", 1000)];
        let mut device = DeviceScan::default();
        // The copy on the device is bigger than its source: it carries a SensMe tag.
        device.files.insert("A/1.flac".into(), (1000 + 6144, 1000));
        let mut manifest = Manifest::default();
        manifest.records.insert(
            "A/1.flac".into(),
            Record { source_size: 1000, source_mtime: 1000, copy_size: 1000 + 6144, tag: "flac-ab-1".into() },
        );
        let tag = |_: &SourceFile| "flac-ab-1".to_string();
        let p = plan(&source, &volumes(100_000, 0), &[device.clone()], &[manifest.clone()], &BTreeMap::new(), tag);
        assert!(p.copies.is_empty(), "{:?}", p.copies);
        assert!(p.stale_files.is_empty());
        // SensMe switched off asks for no tag; the tagged copy already there still counts.
        assert!(plan(&source, &volumes(100_000, 0), &[device.clone()], &[manifest.clone()], &BTreeMap::new(), no_tags)
            .copies
            .is_empty());
        // A new analysis, a changed source, or a changed copy each bring the copy back.
        let newer = |_: &SourceFile| "flac-ab-2".to_string();
        assert_eq!(
            plan(&source, &volumes(100_000, 0), &[device.clone()], &[manifest.clone()], &BTreeMap::new(), newer)
                .copies
                .len(),
            1
        );
        let edited = vec![SourceFile { rel: "A/1.flac".into(), size: 1001, mtime: 2000 }];
        assert_eq!(
            plan(&edited, &volumes(100_000, 0), &[device.clone()], &[manifest.clone()], &BTreeMap::new(), tag)
                .copies
                .len(),
            1
        );
        let mut shrunk = device.clone();
        shrunk.files.insert("A/1.flac".into(), (999, 1000));
        assert_eq!(plan(&source, &volumes(100_000, 0), &[shrunk], &[manifest], &BTreeMap::new(), tag).copies.len(), 1);
    }

    #[test]
    fn an_album_is_the_folder_holding_the_audio_with_its_discs() {
        assert_eq!(album_of("Album/01.flac"), "Album");
        assert_eq!(album_of("Artist/Album/01.flac"), "Artist/Album");
        assert_eq!(album_of("Artist/Box/CD1/01.flac"), "Artist/Box");
        assert_eq!(album_of("Box/Disc 2/01.flac"), "Box");
        assert_eq!(album_of("Box/disk_3/01.flac"), "Box");
        assert_eq!(album_of("CD1/01.flac"), "CD1", "a disc folder at the top is the album");
        assert_eq!(album_of("Artist/CDs I Like/01.flac"), "Artist/CDs I Like");
        assert_eq!(album_of("loose.flac"), "loose.flac");
    }

    /// Audit E7: a discography bigger than either volume splits by album rather than being skipped.
    #[test]
    fn a_discography_splits_across_the_volumes_by_album() {
        let source = vec![
            src("Artist/One/01.flac", 60),
            src("Artist/One/Scans/cover.jpg", 1),
            src("Artist/Two/CD1/01.flac", 30),
            src("Artist/Two/CD2/01.flac", 30),
            src("Artist/photo.jpg", 5),
        ];
        let p = plan(
            &source,
            &volumes(70, 70),
            &[DeviceScan::default(), DeviceScan::default()],
            &[],
            &BTreeMap::new(),
            no_tags,
        );
        assert!(p.skipped.is_empty(), "{:?}", p.skipped);
        assert_ne!(p.assignments["Artist/One"], p.assignments["Artist/Two"]);
        assert_eq!(p.assignments.len(), 2, "the discs are one album: {:?}", p.assignments);
        let copied: Vec<&str> = p.copies.iter().map(|c| c.rel.as_str()).collect();
        assert!(copied.contains(&"Artist/One/Scans/cover.jpg"), "art under an album goes with it");
        assert!(!copied.contains(&"Artist/photo.jpg"), "art above any album is not an album");
    }

    /// Audit F1: Flint sweeps only what its manifest says it wrote. The rest (Music Center's
    /// transfers, another tool's playlist) is listed, and removed only when picked.
    #[test]
    fn flint_sweeps_what_it_wrote_and_lists_the_rest() {
        let source = vec![src("A/1.flac", 10)];
        let mut device = DeviceScan::default();
        device.files.insert("A/1.flac".into(), (10, 1000));
        device.files.insert("A/old.flac".into(), (10, 1000));
        device.files.insert("Gone/1.flac".into(), (10, 1000));
        device.files.insert("Gone/2.flac".into(), (10, 1000));
        device.files.insert("Theirs/1.flac".into(), (10, 1000));
        device.files.insert(MANIFEST_NAME.into(), (10, 1000));
        device.playlists.insert("stale.m3u8".into());
        device.playlists.insert("theirs.m3u8".into());
        device.playlists.insert("Liked Songs.m3u8".into());
        let mut manifest = Manifest::default();
        let rec = Record { source_size: 10, source_mtime: 1000, copy_size: 10, tag: String::new() };
        for rel in ["A/old.flac", "Gone/1.flac", "stale.m3u8"] {
            manifest.records.insert(rel.into(), rec.clone());
        }
        let mut p = plan(&source, &volumes(100, 0), &[device], &[manifest], &BTreeMap::new(), no_tags);
        let pair = |r: &str| (0, r.to_string());
        assert_eq!(p.stale_files, vec![pair("A/old.flac"), pair("Gone/1.flac")]);
        assert_eq!(p.stale_playlists, vec![pair("stale.m3u8")]);
        assert_eq!(p.foreign_files, vec![pair("Gone/2.flac"), pair("Theirs/1.flac")]);
        assert_eq!(p.foreign_playlists, vec![pair("theirs.m3u8")]);
        // Ticking a folder takes all of it; what is not ticked stays listed.
        let names: Vec<(String, usize)> = p.foreign().into_iter().map(|f| (f.name, f.files)).collect();
        let theirs = ("Theirs".to_string(), 1);
        assert_eq!(names, vec![("Gone".to_string(), 1), theirs, ("theirs.m3u8".to_string(), 1)]);
        p.also_remove(|v, name| v == 0 && (name == "Gone" || name == "theirs.m3u8"));
        assert_eq!(p.stale_files, vec![pair("A/old.flac"), pair("Gone/1.flac"), pair("Gone/2.flac")]);
        assert_eq!(p.stale_playlists, vec![pair("stale.m3u8"), pair("theirs.m3u8")]);
        assert_eq!(p.foreign_files, vec![pair("Theirs/1.flac")]);
        assert!(p.foreign_playlists.is_empty());
        let names: Vec<(String, usize)> = p.foreign().into_iter().map(|f| (f.name, f.files)).collect();
        assert_eq!(names, vec![("Theirs".to_string(), 1)]);
    }

    /// A file at a path the library has is the library's own track, copied by Sony-sync or a Flint
    /// before the manifest: it may be replaced or moved, and counts as room.
    #[test]
    fn a_copy_of_a_library_track_is_flints_without_a_manifest() {
        let source = vec![src("A/1.flac", 10)];
        let mut device = DeviceScan::default();
        device.files.insert("A/1.flac".into(), (10, 1000));
        // The album moves to the card, which has room; the old copy is Flint's to sweep.
        let p = plan(&source, &volumes(5, 100), &[device, DeviceScan::default()], &[], &BTreeMap::new(), no_tags);
        assert_eq!(p.assignments["A"], 1);
        assert_eq!(p.stale_files, vec![(0, "A/1.flac".to_string())]);
        assert!(p.foreign_files.is_empty());
    }

    #[test]
    fn an_album_that_fits_nowhere_is_skipped_and_left_alone() {
        let source = vec![src("Big/1.flac", 500), src("Small/1.flac", 10)];
        let mut device = DeviceScan::default();
        device.files.insert("Big/1.flac".into(), (500, 1000));
        let p = plan(&source, &volumes(100, 100), &[device, DeviceScan::default()], &[], &BTreeMap::new(), no_tags);
        assert_eq!(p.skipped, vec!["Big".to_string()]);
        assert!(p.stale_files.is_empty(), "a skipped album must not be swept: {:?}", p.stale_files);
        assert_eq!(p.copies.len(), 1);
        assert_eq!(p.bytes_to_copy(p.assignments["Small"]), 10);
    }

    #[test]
    fn a_manifest_survives_a_round_trip() {
        let d = std::env::temp_dir().join(format!("flint-manifest-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        let mut m = Manifest::default();
        m.records.insert(
            "Artist/01 tab\tname.flac".into(),
            Record { source_size: 42, source_mtime: 7, copy_size: 48, tag: "flac-ab-1".into() },
        );
        m.save(&d).unwrap();
        let back = Manifest::load(&d);
        assert_eq!(back.records["Artist/01 tab name.flac"].copy_size, 48);
        assert_eq!(Manifest::load(&d.join("nowhere")).records.len(), 0);
        fs::remove_dir_all(&d).unwrap();
    }

    /// Audit E8: `../Album/01.flac` in `Library/Playlists/mix.m3u` is the album beside the folder,
    /// a library-relative line still works, and a Windows-1252 file is read rather than failing.
    #[test]
    fn playlist_lines_resolve_from_the_playlists_folder_and_windows_text_is_read() {
        let d = std::env::temp_dir().join(format!("flint-sync-m3u-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Café/Album")).unwrap();
        fs::create_dir_all(d.join("Playlists")).unwrap();
        fs::write(d.join("Café/Album/01.flac"), b"xx").unwrap();
        fs::write(d.join("Café/Album/02.flac"), b"xx").unwrap();
        fs::write(d.join("Playlists/rel.m3u8"), "../Café/Album/01.flac\nCafé/Album/02.flac\n").unwrap();
        fs::write(d.join("Playlists/win.m3u"), b"..\x2fCaf\xe9/Album/01.flac\r\n").unwrap();
        let got = read_playlists(&d.join("Playlists"), &d).unwrap();
        assert_eq!(got["rel.m3u8"], vec!["Café/Album/01.flac", "Café/Album/02.flac"]);
        assert_eq!(got["win.m3u"], vec!["Café/Album/01.flac"]);
        assert_eq!(cp1252(b"\x80\x81\xe9"), "€\u{fffd}é");
        fs::remove_dir_all(&d).unwrap();
    }

    /// The header and trailer are copied from a real MusicBee 3 playlist (2026-10-08); only the
    /// track count and the paths are this test's own.
    #[test]
    fn a_musicbee_playlist_is_read_in_order_and_an_m3u8_of_the_same_name_wins() {
        const HEADER: &[u8] =
            b"\x05\x00\x00\x00\x24\x00\x00C:\\Users\\Owner\\Music\\\x000\x00False\x00\x00-2\x00\x04\x01\
            \xff\xff\xff\xff\x00\x00\x00\x00\xff\xff\xff\xff";
        let d = std::env::temp_dir().join(format!("flint-sync-mbp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Album")).unwrap();
        fs::create_dir_all(d.join("Playlists")).unwrap();
        // A name long enough that its length needs two varint bytes, as real paths do.
        let long = format!("Album/{}.flac", "é".repeat(80));
        let names = ["Album/02.flac", long.as_str(), "Album/01.flac"];
        let mut mbp = HEADER.to_vec();
        mbp.extend(&(names.len() as u32).to_le_bytes());
        for (i, name) in names.iter().enumerate() {
            fs::write(d.join(name), b"xx").unwrap();
            let path = d.join(name).to_string_lossy().into_owned();
            if i > 0 {
                mbp.extend([0xff; 4]);
            }
            let mut n = path.len();
            while n >= 0x80 {
                mbp.push((n & 0x7f) as u8 | 0x80);
                n >>= 7;
            }
            mbp.push(n as u8);
            mbp.extend(path.as_bytes());
        }
        mbp.extend(b"\xff\xff\xff\xff\x00\x00\x00\x00");
        fs::write(d.join("Playlists/Mix.mbp"), &mbp).unwrap();
        fs::write(d.join("Playlists/Both.mbp"), &mbp).unwrap();
        fs::write(d.join("Playlists/Both.m3u8"), "../Album/01.flac\n").unwrap();
        let got = read_playlists(&d.join("Playlists"), &d).unwrap();
        assert_eq!(got["Mix.m3u8"], names);
        assert_eq!(got["Both.m3u8"], vec!["Album/01.flac"]);
        assert_eq!(got.len(), 2);
        assert!(mbp_tracks(b"\xff\xff\xff\xff\xff\xff").is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_drive_is_synced_into_its_music_folder_unless_flint_already_mirrored_beside_it() {
        let d = std::env::temp_dir().join(format!("flint-sync-root-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (player, plain, legacy) = (d.join("player"), d.join("plain"), d.join("legacy"));
        fs::create_dir_all(player.join("MUSIC")).unwrap();
        fs::create_dir_all(plain.join("Album")).unwrap();
        fs::create_dir_all(legacy.join("MUSIC")).unwrap();
        // The owner's player after the 2026-10-08 sync: a manifest at the drive root naming nothing.
        Manifest::default().save(&player).unwrap();
        let mut earlier = Manifest::default();
        earlier.records.insert(
            "Album/01.flac".into(),
            Record { source_size: 1, source_mtime: 1, copy_size: 1, tag: String::new() },
        );
        earlier.save(&legacy).unwrap();

        assert_eq!(sync_root(&player), player.join("MUSIC"));
        assert_eq!(sync_root(&player.join("MUSIC")), player.join("MUSIC"));
        assert_eq!(sync_root(&plain), plain);
        assert_eq!(sync_root(&legacy), legacy);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn scanning_a_library_finds_audio_playlists_and_sidecars() {
        let d = std::env::temp_dir().join(format!("flint-sync-scan-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Artist/Album")).unwrap();
        for f in ["Artist/Album/01.flac", "Artist/Album/01.lrc", "Artist/cover.jpg", "mix.m3u8"] {
            fs::write(d.join(f), b"xx").unwrap();
        }
        let files = scan_library(&d).unwrap();
        assert_eq!(
            files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>(),
            vec!["Artist/Album/01.flac", "Artist/Album/01.lrc", "Artist/cover.jpg"],
            "art and lyrics come too — Music Center transfers artwork, and Cinder reads .lrc",
        );
        assert!(!files[0].is_sidecar() && files[1].is_sidecar() && files[2].is_sidecar());
        assert_eq!(files[0].folder(), "Artist/Album");
        let scan = scan_volume(&d).unwrap();
        assert_eq!(scan.playlists.iter().map(String::as_str).collect::<Vec<_>>(), vec!["mix.m3u8"]);
        assert_eq!(scan.files.len(), 3);
        fs::remove_dir_all(&d).unwrap();
    }

    /// What the player keeps for itself is not the sync's to remove, even when the sync is given
    /// the top of the drive and the library no longer holds anything: ratings and play counts
    /// (`cinder_stats.tsv`), saved views (`cinder_views.conf`) and the playlists made on the
    /// player, with their covers (`cinder_playlists/`).
    #[test]
    fn the_players_own_files_are_never_planned_for_removal() {
        let d = std::env::temp_dir().join(format!("flint-sync-own-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("cinder_playlists")).unwrap();
        for f in ["cinder_stats.tsv", "cinder_views.conf", "cinder_playlists/night.m3u8", "cinder_playlists/night.jpg"]
        {
            fs::write(d.join(f), b"xx").unwrap();
        }
        let scan = scan_volume(&d).unwrap();
        assert!(scan.playlists.is_empty(), "only playlists at the top of the volume are the sync's");
        let p = plan(&[], &volumes(100, 0)[..1], &[scan], &[], &BTreeMap::new(), no_tags);
        assert_eq!((p.stale_files, p.stale_playlists), (vec![], vec![]));
        fs::remove_dir_all(&d).unwrap();
    }

    /// A temporary file a pulled cable left behind is swept; nothing else with a dot is touched.
    #[test]
    fn a_leftover_partial_is_swept_and_other_hidden_files_are_not() {
        let d = std::env::temp_dir().join(format!("flint-sync-partial-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("Album")).unwrap();
        fs::write(d.join("Album/01.flac"), b"xx").unwrap();
        fs::write(d.join("Album/.02.flac.flint-partial"), b"half").unwrap();
        fs::write(d.join("Album/._01.flac"), b"macOS metadata").unwrap();
        fs::write(d.join(".scrobbler.log"), b"#AUDIOSCROBBLER/1.1\n").unwrap();
        let scan = scan_volume(&d).unwrap();
        assert_eq!(scan.partials, vec!["Album/.02.flac.flint-partial".to_string()]);
        let source = vec![src("Album/01.flac", 2)];
        let p = plan(&source, &volumes(100, 0)[..1], &[scan], &[], &BTreeMap::new(), no_tags);
        assert_eq!(p.stale_files, vec![(0, "Album/.02.flac.flint-partial".to_string())]);
        fs::remove_dir_all(&d).unwrap();
    }

    /// Equal room on both volumes: the album goes to internal memory, as `choose_volume` has always
    /// said. `max_by_key` returns the last of equal keys, so it used to go to the card.
    #[test]
    fn a_tie_goes_to_internal_memory() {
        let source = vec![src("A/1.flac", 10)];
        let p = plan(
            &source,
            &volumes(50, 50),
            &[DeviceScan::default(), DeviceScan::default()],
            &[],
            &BTreeMap::new(),
            no_tags,
        );
        assert_eq!(p.assignments["A"], 0);
    }

    /// The folder index gives the same placements the per-group walk gave, on a library big
    /// enough that the walk took seconds.
    #[test]
    fn albums_already_on_a_volume_stay_there_at_scale() {
        let mut source = Vec::new();
        let (mut internal, mut card) = (DeviceScan::default(), DeviceScan::default());
        for a in 0..2000 {
            for t in 0..10 {
                let rel = format!("Album {a:04}/{t:02}.flac");
                source.push(src(&rel, 10));
                if a % 3 == 0 {
                    card.files.insert(rel, (10, 1000));
                } else if a % 3 == 1 {
                    internal.files.insert(rel, (10, 1000));
                }
            }
        }
        let started = std::time::Instant::now();
        let p = plan(&source, &volumes(1 << 40, 1 << 40), &[internal, card], &[], &BTreeMap::new(), no_tags);
        assert!(started.elapsed().as_secs() < 5, "planning 20,000 files took {:?}", started.elapsed());
        for a in 0..2000 {
            let want = match a % 3 {
                0 => Some(1),
                1 => Some(0),
                _ => None,
            };
            if let Some(v) = want {
                assert_eq!(p.assignments[&format!("Album {a:04}")], v, "Album {a:04} moved");
            }
        }
        assert!(p.stale_files.is_empty());
    }

    /// Art and lyrics go where their album goes, a folder with no music in it is not an album, and
    /// a sidecar already on the player is left alone rather than swept.
    #[test]
    fn art_and_lyrics_travel_with_their_album_and_are_never_swept() {
        let f = |rel: &str, size: u64| SourceFile { rel: rel.into(), size, mtime: 1 };
        let source = vec![
            f("Album/01.flac", 1_000_000),
            f("Album/cover.jpg", 40_000),
            f("Album/01.lrc", 2_000),
            // Nothing but pictures: not an album, and must not be planned onto a volume.
            f("Snapshots/holiday.jpg", 5_000_000),
        ];
        let volumes = vec![Volume { name: "internal".into(), root: "/int".into(), budget_bytes: 8_000_000 }];
        // The player already holds a cover another tool put there.
        let mut scan = DeviceScan::default();
        scan.files.insert("Album/other-art.png".into(), (1234, 1));
        scan.files.insert("Stale/gone.flac".into(), (999, 1));
        let mut manifest = Manifest::default();
        manifest.records.insert(
            "Stale/gone.flac".into(),
            Record { source_size: 999, source_mtime: 1, copy_size: 999, tag: String::new() },
        );
        let plan = plan(&source, &volumes, &[scan], &[manifest], &BTreeMap::new(), |_| String::new());

        let copied: Vec<&str> = plan.copies.iter().map(|c| c.rel.as_str()).collect();
        assert_eq!(copied, vec!["Album/01.flac", "Album/01.lrc", "Album/cover.jpg"]);
        assert_eq!(plan.assignments.get("Album"), Some(&0));
        assert!(!plan.assignments.contains_key("Snapshots"), "a folder of pictures is not an album");
        // The stale sweep still removes the orphan track, and still leaves the art alone.
        let stale: Vec<&str> = plan.stale_files.iter().map(|(_, r)| r.as_str()).collect();
        assert_eq!(stale, vec!["Stale/gone.flac"]);
    }
    /// A song stored once whose kept album fits on no volume: the other album gets its own copy,
    /// rather than an entry pointing at a file that is not going on the player.
    #[test]
    fn a_kept_album_that_does_not_fit_gives_the_song_back() {
        let d = std::env::temp_dir().join(format!("flint-sync-unplaced-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (lib, player) = (d.join("lib"), d.join("player"));
        let flac = |md5: u8, pad: usize| {
            let mut info = vec![0u8; 34];
            info[18..34].copy_from_slice(&[md5; 16]);
            let mut f = crate::flac::encode_metadata(&[], &[crate::flac::Block { kind: 0, data: info }]).unwrap();
            f.extend(std::iter::repeat_n(0xffu8, pad));
            f
        };
        for dir in [lib.join("Big"), lib.join("Best Of"), player.clone()] {
            fs::create_dir_all(&dir).unwrap();
        }
        fs::write(lib.join("Big/01.flac"), flac(7, 10)).unwrap();
        fs::write(lib.join("Big/02.flac"), flac(8, 4000)).unwrap();
        fs::write(lib.join("Best Of/09.flac"), flac(7, 10)).unwrap();
        let mut cache = crate::cache::Cache::open(&d.join("cache")).unwrap();
        let volumes = [player.clone()];
        let shared = [crate::shared::Pair { keep: "Big/01.flac".into(), also: "Best Of/09.flac".into() }];
        let req = Request {
            library: &lib,
            volumes: &volumes,
            budget_gb: &[Some(1000.0 / (1024.0 * 1024.0 * 1024.0))],
            playlists: None,
            sensme: false,
            extras: false,
            shared: &shared,
        };
        let p = prepare(&req, &mut cache, &mut |_| {}).unwrap();
        assert!(!p.plan.assignments.contains_key("Big"), "the test needs Big not to fit");
        let copies: Vec<&str> = p.plan.copies.iter().map(|c| c.rel.as_str()).collect();
        assert_eq!(copies, ["Best Of/09.flac"]);
        assert!(p.plan.shared.is_empty() && p.plan.shared_lists.is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    /// A player that already holds the library's files where Flint would put them, with no
    /// manifest (Sony-sync's copies): the identical one is kept and claimed, the rest copied.
    #[test]
    fn a_file_already_on_the_player_is_kept_not_copied_again() {
        let d = std::env::temp_dir().join(format!("flint-sync-kept-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        let (lib, player) = (d.join("lib"), d.join("player"));
        let flac = |artist: &[u8]| {
            let mut info = vec![0u8; 34];
            info[18..34].copy_from_slice(&[7; 16]);
            let blocks =
                [crate::flac::Block { kind: 0, data: info }, crate::flac::Block { kind: 4, data: artist.to_vec() }];
            let mut f = crate::flac::encode_metadata(&[], &blocks).unwrap();
            f.extend_from_slice(b"\xff\xf8frames");
            f
        };
        for dir in [lib.join("A - Album"), player.join("MUSIC").join("A - Album")] {
            fs::create_dir_all(&dir).unwrap();
        }
        for n in ["01", "02", "03"] {
            fs::write(lib.join("A - Album").join(format!("{n}.flac")), flac(b"artist=A")).unwrap();
        }
        let on_player = player.join("MUSIC").join("A - Album");
        fs::write(on_player.join("01.flac"), flac(b"artist=A")).unwrap();
        fs::write(on_player.join("03.flac"), flac(b"artist=B")).unwrap(); // retagged since
        let mut cache = crate::cache::Cache::open(&d.join("cache")).unwrap();
        let volumes = [player.clone()];
        let req = Request {
            library: &lib,
            volumes: &volumes,
            budget_gb: &[Some(1.0)],
            playlists: None,
            sensme: false,
            extras: false,
            shared: &[],
        };
        let p = prepare(&req, &mut cache, &mut |_| {}).unwrap();
        let kept: Vec<&str> = p.plan.kept.iter().map(|(_, rel, _)| rel.as_str()).collect();
        let copies: Vec<&str> = p.plan.copies.iter().map(|c| c.rel.as_str()).collect();
        assert_eq!(kept, ["A - Album/01.flac"]);
        assert_eq!(copies, ["A - Album/02.flac", "A - Album/03.flac"]);
        assert!(p.plan.stale_files.is_empty() && p.plan.foreign_files.is_empty());

        let Prepared { plan, volumes, mut manifests, .. } = p;
        crate::apply::apply(&plan, &lib, &volumes, &mut manifests, |_| None, false, || false, |_| {}).unwrap();
        let again = prepare(&req, &mut cache, &mut |_| {}).unwrap();
        assert!(again.is_empty(), "kept {:?}, copies {:?}", again.plan.kept, again.plan.copies);
        let _ = fs::remove_dir_all(&d);
    }

    /// Notepad and many players write a byte order mark; it became part of the first line, and
    /// the first song left the playlist.
    #[test]
    fn a_playlist_with_a_byte_order_mark_keeps_its_first_song() {
        let d = std::env::temp_dir().join(format!("flint-bom-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("lib/A")).unwrap();
        fs::create_dir_all(d.join("lists")).unwrap();
        fs::write(d.join("lib/A/1.flac"), b"x").unwrap();
        fs::write(d.join("lib/A/2.flac"), b"x").unwrap();
        fs::write(d.join("lists/mix.m3u8"), "\u{feff}A/1.flac\r\nA/2.flac\r\n").unwrap();
        let lists = read_playlists(&d.join("lists"), &d.join("lib")).unwrap();
        assert_eq!(lists["mix.m3u8"], ["A/1.flac", "A/2.flac"]);
        let _ = fs::remove_dir_all(&d);
    }

    /// A manifest that is there but cannot be read is not an empty one: the copy would be saved
    /// over it, and Flint would forget what it put on the player.
    #[test]
    fn a_manifest_that_cannot_be_read_stops_the_plan() {
        let d = std::env::temp_dir().join(format!("flint-badmanifest-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("lib/A")).unwrap();
        // A folder in the manifest's place: there, and unreadable as a file on every system.
        fs::create_dir_all(d.join("card").join(MANIFEST_NAME)).unwrap();
        fs::write(d.join("lib/A/1.mp3"), b"x").unwrap();
        let mut cache = crate::cache::Cache::open(&d.join("cache")).unwrap();
        let request = Request {
            library: &d.join("lib"),
            volumes: &[d.join("card")],
            budget_gb: &[Some(1.0)],
            playlists: None,
            sensme: false,
            extras: false,
            shared: &[],
        };
        let got = prepare(&request, &mut cache, &mut |_| {});
        let _ = fs::remove_dir_all(&d);
        assert!(got.is_err_and(|e| e.contains(MANIFEST_NAME)));
    }

    /// One damaged byte costs one record, not all of them.
    #[test]
    fn a_damaged_line_does_not_empty_the_manifest() {
        let d = std::env::temp_dir().join(format!("flint-damaged-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(Manifest::path(&d), b"# flint manifest\nA/1.flac\t1\t2\t3\t\n\xff\xfe\n").unwrap();
        assert!(Manifest::load(&d).records.contains_key("A/1.flac"));
        let _ = fs::remove_dir_all(&d);
    }
}
