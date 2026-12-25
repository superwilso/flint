//! Carrying out a plan: copy, tag, write playlists, sweep, record.
//!
//! Every write here is a temporary file and a rename, so a cable pulled mid-copy leaves either the
//! old file or the new one, never half of either. The temporary lives beside its destination, on the
//! same volume, because a rename across volumes is a copy.
//!
//! Order matters: the sweep runs first, so space freed by removals is available to the copies that
//! follow. The manifest is saved as work finishes, so an interrupted run does not forget what it
//! copied — [`crate::sync::Manifest`] explains why the manifest exists at all.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::cache::write_atomic;
use crate::sync::{Copy, Manifest, Plan, Record, Volume};
use crate::{flac, id3};

/// Save the manifests after this many copies, so little is lost if the run is cut short.
const SAVE_EVERY: usize = 50;

#[derive(Debug)]
pub enum Event {
    Removed { volume: usize, rel: String },
    Copied { done: usize, total: usize, rel: String, volume: usize, tagged: bool },
    Playlist { name: String, volume: usize, tracks: usize },
    Failed { what: String, error: String },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub copied: usize,
    pub tagged: usize,
    pub bytes: u64,
    pub removed: usize,
    pub playlists: usize,
    pub failed: usize,
    /// The run was told to stop and left the rest of the copies, and the playlists, for next time.
    pub stopped: bool,
}

pub(crate) fn device_path(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part))
}

fn temp_beside(dst: &Path) -> PathBuf {
    let name = dst.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
    dst.with_file_name(format!(".{name}.flint-partial"))
}

/// Copy `src` to `dst` through a temporary file beside it.
///
/// A failed copy takes its temporary file with it, as the tagging copies in `flac` and `id3` do. Left
/// behind, it would be invisible to every later scan (the name starts with a dot) and would hold the
/// space it took — on a volume that is full, which is the usual reason a copy fails, that can be a
/// whole hi-res track's worth.
fn copy_plain(src: &Path, dst: &Path) -> io::Result<u64> {
    let tmp = temp_beside(dst);
    let bytes = match fs::copy(src, &tmp) {
        Ok(n) => n,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if let Err(e) = fs::rename(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(bytes)
}

/// The widest FLAC the player decodes. Sony's PlayerService carries libFLAC 1.3.2, which cannot
/// parse a 32-bit frame: the track opens, then playback hangs (Cinder's analysis/RE_32bit_flac.md).
const PLAYER_MAX_BITS: u8 = 24;

/// A FLAC too wide for the player, re-encoded at 24 bits into a temporary file, tags and cover kept.
/// `None` when it needs no conversion, or when FFmpeg is missing or fails: then the original is
/// copied as it is and `flint check` has already said the player cannot play it.
///
/// ponytail: the low 8 bits are dropped, not dithered. At 24 bits that is noise 144 dB down.
fn narrowed(src: &Path, ffmpeg: Option<&Path>) -> Option<PathBuf> {
    if crate::lint::flac_bits(src)? <= PLAYER_MAX_BITS {
        return None;
    }
    let ffmpeg = ffmpeg.map(Path::to_path_buf).or_else(|| crate::engine::locate_ffmpeg().ok())?;
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let out = std::env::temp_dir().join(format!("flint-24bit-{}-{n}.flac", std::process::id()));
    let ok = crate::engine::quiet(&mut std::process::Command::new(ffmpeg))
        .args(["-nostdin", "-v", "error", "-y", "-i"])
        .arg(src)
        .args(["-map", "0", "-map_metadata", "0", "-c:v", "copy"])
        .args(["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24", "-f", "flac"])
        .arg(&out)
        .status()
        .is_ok_and(|s| s.success());
    if ok && crate::lint::flac_bits(&out) == Some(PLAYER_MAX_BITS) {
        Some(out)
    } else {
        let _ = fs::remove_file(&out);
        None
    }
}

/// Copy one file to its volume, tagging it on the way when there is a tag for it, and narrowing a
/// FLAC the player cannot decode to 24 bits.
///
/// The copy is then looked at where it landed: a network drive can say a file was written when it
/// was not (Windows' Wi-Fi drive uploads on close and drops that error; 11-17 it left songs empty
/// on a player), so a copy whose size there is not what was written is a failed copy.
fn copy_one(src: &Path, dst: &Path, payload: Option<&[u8]>) -> io::Result<(u64, bool)> {
    let narrow = if has_flac_ext(dst) { narrowed(src, None) } else { None };
    // Conversion changes the audio identity. Only accept a completed output whose
    // key matches the temporary conversion. Never use a tag or basename as proof.
    let converted = narrow.as_ref().and_then(|file| {
        let key = crate::cache::content_key;
        Some((key(src).ok()??, key(file).ok()??))
    });
    let r = copy_from(narrow.as_deref().unwrap_or(src), dst, payload);
    if let Some(tmp) = narrow {
        let _ = fs::remove_file(tmp);
    }
    let (len, tagged) = r?;
    match fs::metadata(dst).map(|m| m.len()) {
        Ok(there) if there == len => {
            if let Some((source, output)) = converted {
                if crate::cache::content_key(dst).ok().flatten().as_ref() == Some(&output) {
                    if let Err(e) = remember_conversion(&source, &output) {
                        eprintln!("Moods conversion map skipped: {e}")
                    }
                }
            }
            Ok((len, tagged))
        }
        Ok(there) => Err(io::Error::other(format!(
            "the copy arrived as {there} bytes, not {len}: the connection lost it, and the next sync tries again"
        ))),
        Err(e) => Err(e),
    }
}

fn has_flac_ext(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("flac"))
}

fn copy_from(src: &Path, dst: &Path, payload: Option<&[u8]>) -> io::Result<(u64, bool)> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let ext = dst.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match (payload, ext.as_str()) {
        (Some(payload), "flac") => {
            let r = flac::copy_with_smfm(src, dst, payload).map_err(io::Error::other)?;
            Ok((r.copy_len, true))
        }
        (Some(payload), "mp3") => {
            let r = id3::copy_with_smfmf(src, dst, payload).map_err(io::Error::other)?;
            Ok((r.copy_len, true))
        }
        _ => Ok((copy_plain(src, dst)?, false)),
    }
}

/// A copy's folders take the library's capitals. exFAT and FAT find `Album` when asked for `album`
/// and keep the old name, so every later scan read another path and copied the album again. On a
/// case-sensitive disk the wanted name is not found, and nothing is renamed.
fn match_capitals(root: &Path, rel: &str, seen: &mut std::collections::HashSet<PathBuf>) {
    let Some((dirs, _)) = rel.rsplit_once('/') else { return };
    let mut at = root.to_path_buf();
    for want in dirs.split('/') {
        let next = at.join(want);
        if seen.insert(next.clone()) && next.is_dir() {
            let Ok(entries) = fs::read_dir(&at) else { return };
            let names: Vec<_> = entries.flatten().map(|e| e.file_name()).collect();
            let lower = want.to_lowercase();
            let old = names.iter().find(|n| n.to_string_lossy().to_lowercase() == lower);
            if let Some(old) = old.filter(|_| !names.iter().any(|n| n == want)) {
                let old = at.join(old);
                if cfg!(target_os = "linux") {
                    // Linux does nothing for a rename that changes only the case: go by a third name.
                    let via = at.join(format!(".{want}.flint-case"));
                    if fs::rename(&old, &via).is_ok() && fs::rename(&via, &next).is_err() {
                        let _ = fs::rename(&via, &old);
                    }
                } else {
                    let _ = fs::rename(&old, &next);
                }
            }
        }
        at = next;
    }
}

/// Remove the directories a swept file leaves behind, up to (but not including) the volume root.
fn prune_empty(root: &Path, from: &Path) {
    let mut dir = from.parent().map(Path::to_path_buf);
    while let Some(d) = dir {
        if d == root || !d.starts_with(root) {
            return;
        }
        if fs::read_dir(&d).map(|mut e| e.next().is_some()).unwrap_or(true) {
            return;
        }
        if fs::remove_dir(&d).is_err() {
            return;
        }
        dir = d.parent().map(Path::to_path_buf);
    }
}

/// Carry out `plan`. `payload_for` gives the SensMe result for a copy's tag, or `None` to copy the
/// file untouched. With `dry_run`, nothing is written and the events describe what would happen.
///
/// `stop` is asked before each copy. Once it says yes, the copies not yet made and the playlists
/// are left for the next run — a playlist written now could name tracks that are not there — and
/// the manifests are saved, so what was copied is not copied again. Stopping between files is safe:
/// each file is written under a temporary name and renamed, so none is ever half there.
#[allow(clippy::too_many_arguments)]
pub fn apply(
    plan: &Plan,
    source_root: &Path,
    volumes: &[Volume],
    manifests: &mut [Manifest],
    payload_for: impl Fn(&Copy) -> Option<Vec<u8>>,
    dry_run: bool,
    stop: impl Fn() -> bool,
    mut on_event: impl FnMut(&Event),
) -> io::Result<Outcome> {
    // One copy to a drive at a time, across every Flint on this PC ([`crate::lock`]).
    let one = if dry_run { None } else { Some(crate::lock::drives(volumes.iter().map(|v| v.root.as_path()))?) };
    if let Some(one) = &one {
        one.touch();
    }
    let mut out = Outcome::default();

    // The sweep first: removals free space for the copies.
    for (v, rel) in &plan.stale_files {
        let path = device_path(&volumes[*v].root, rel);
        if !dry_run {
            if let Err(e) = fs::remove_file(&path) {
                out.failed += 1;
                on_event(&Event::Failed { what: path.display().to_string(), error: e.to_string() });
                continue;
            }
            prune_empty(&volumes[*v].root, &path);
        }
        manifests.get_mut(*v).map(|m| m.records.remove(rel));
        out.removed += 1;
        on_event(&Event::Removed { volume: *v, rel: rel.clone() });
    }
    for (v, name) in &plan.stale_playlists {
        let path = volumes[*v].root.join(name);
        if !dry_run {
            if let Err(e) = fs::remove_file(&path) {
                out.failed += 1;
                on_event(&Event::Failed { what: path.display().to_string(), error: e.to_string() });
                continue;
            }
        }
        manifests.get_mut(*v).map(|m| m.records.remove(name));
        out.removed += 1;
        on_event(&Event::Removed { volume: *v, rel: name.clone() });
    }

    // Files that were already there, claimed as Flint's like a copy it made.
    if !dry_run {
        for (v, rel, record) in &plan.kept {
            manifests.get_mut(*v).map(|m| m.records.insert(rel.clone(), record.clone()));
        }
    }

    // After the sweep, so a folder it emptied is already gone.
    if !dry_run {
        let mut seen = std::collections::HashSet::new();
        for c in &plan.copies {
            match_capitals(&volumes[c.volume].root, &c.rel, &mut seen);
        }
    }

    let total = plan.copies.len();
    // Copies since the manifests were last saved. Counted separately from `out.copied`, which
    // stays put while copies fail: `copied % SAVE_EVERY` read 0 on every failure before the first
    // success, and rewrote every manifest once per failed file.
    let mut unsaved = 0;
    for (i, c) in plan.copies.iter().enumerate() {
        if stop() {
            out.stopped = true;
            break;
        }
        let src = device_path(source_root, &c.rel);
        let dst = device_path(&volumes[c.volume].root, &c.rel);
        let payload = if c.tag.is_empty() { None } else { payload_for(c) };
        if dry_run {
            out.copied += 1;
            out.bytes += c.source_size;
            out.tagged += usize::from(payload.is_some());
            on_event(&Event::Copied {
                done: i + 1,
                total,
                rel: c.rel.clone(),
                volume: c.volume,
                tagged: payload.is_some(),
            });
            continue;
        }
        match copy_one(&src, &dst, payload.as_deref()) {
            Ok((copy_size, tagged)) => {
                out.copied += 1;
                out.bytes += copy_size;
                out.tagged += usize::from(tagged);
                if let Some(m) = manifests.get_mut(c.volume) {
                    m.records.insert(
                        c.rel.clone(),
                        Record {
                            source_size: c.source_size,
                            source_mtime: c.source_mtime,
                            copy_size,
                            tag: if tagged { c.tag.clone() } else { String::new() },
                        },
                    );
                }
                on_event(&Event::Copied { done: i + 1, total, rel: c.rel.clone(), volume: c.volume, tagged });
                unsaved += 1;
            }
            Err(e) => {
                out.failed += 1;
                on_event(&Event::Failed { what: c.rel.clone(), error: e.to_string() });
            }
        }
        if unsaved == SAVE_EVERY {
            save_manifests(volumes, manifests)?;
            unsaved = 0;
        }
    }

    let none = std::collections::BTreeMap::new();
    let playlists = if out.stopped { &none } else { &plan.playlists };
    for (name, (v, tracks)) in playlists {
        let path = volumes[*v].root.join(name);
        let body = playlist_body(tracks);
        // In the manifest like a copy, so a later sync knows this playlist is Flint's to remove.
        // Recorded when it already matches too: one an older Flint wrote is claimed that way.
        let claim = |m: &mut [Manifest]| {
            if !dry_run {
                let record =
                    Record { source_size: 0, source_mtime: 0, copy_size: body.len() as u64, tag: String::new() };
                m.get_mut(*v).map(|m| m.records.insert(name.clone(), record));
            }
        };
        if fs::read_to_string(&path).is_ok_and(|on_device| on_device == body) {
            claim(manifests);
            continue;
        }
        if !dry_run {
            let tmp = temp_beside(&path);
            if let Err(e) = fs::write(&tmp, body.as_bytes()).and_then(|()| fs::rename(&tmp, &path)) {
                out.failed += 1;
                on_event(&Event::Failed { what: path.display().to_string(), error: e.to_string() });
                continue;
            }
        }
        claim(manifests);
        out.playlists += 1;
        on_event(&Event::Playlist { name: name.clone(), volume: *v, tracks: tracks.len() });
    }

    // The songs stored once, after the copies they name. Left for the next run after a Stop, like
    // the playlists.
    if !out.stopped && !dry_run {
        for (v, body) in &plan.shared_lists {
            let path = volumes[*v].root.join(crate::shared::LIST_NAME);
            let done = match body {
                Some(b) => write_atomic(&path, b.as_bytes()),
                None => {
                    fs::remove_file(&path)
                        .or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
                }
            };
            if let Err(e) = done {
                out.failed += 1;
                on_event(&Event::Failed { what: path.display().to_string(), error: e.to_string() });
            }
        }
    }

    if !dry_run {
        save_manifests(volumes, manifests)?;
    }
    Ok(out)
}

/// What a playlist file holds: one library-relative path per line, `/` separated, as Sony-sync wrote
/// them and as the player reads them.
fn playlist_body(tracks: &[String]) -> String {
    tracks.iter().map(|t| format!("{t}\n")).collect()
}

/// The playlists whose file on the device does not already say what the plan says.
pub fn playlists_to_write(plan: &Plan, volumes: &[Volume]) -> Vec<String> {
    plan.playlists
        .iter()
        .filter(|(name, (v, tracks))| {
            let path = volumes[*v].root.join(name);
            !fs::read_to_string(&path).is_ok_and(|on_device| on_device == playlist_body(tracks))
        })
        .map(|(name, _)| name.clone())
        .collect()
}

fn save_manifests(volumes: &[Volume], manifests: &[Manifest]) -> io::Result<()> {
    for (v, m) in manifests.iter().enumerate() {
        if let Some(volume) = volumes.get(v) {
            m.save(&volume.root)?;
        }
    }
    Ok(())
}

fn remember_conversion(source: &str, output: &str) -> io::Result<()> {
    let dir = crate::cache::default_dir().join("moods");
    fs::create_dir_all(&dir)?;
    let path = dir.join("conversions.tsv");
    let mut data = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e),
    };
    let row = format!("{source}\t{output}");
    if data.lines().any(|l| l == row) {
        return Ok(());
    }
    data.push_str(&row);
    data.push('\n');
    write_atomic(&path, data.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::{self, DeviceScan, SourceFile};
    use std::collections::BTreeMap;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("flint-apply-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    /// A FLAC the player cannot decode is narrowed to 24 bits; one it can is copied as it is, and
    /// so is a wide one when FFmpeg fails (here: a path that is not FFmpeg). The real conversion
    /// runs when FFmpeg is found (FLINT_FFMPEG or PATH), and is skipped, saying so, when it is not.
    #[test]
    fn a_32_bit_flac_is_narrowed_to_24_and_anything_else_is_left_alone() {
        let d = tmpdir("narrow");
        // STREAMINFO bytes 10-13: 44.1 kHz, two channels, then bits-1 (15 = 16-bit, 31 = 32-bit).
        let with_bits = |nibbles: [u8; 4]| {
            let mut info = vec![0u8; 34];
            info[10..14].copy_from_slice(&nibbles);
            let mut out = flac::encode_metadata(&[], &[flac::Block { kind: 0, data: info }]).unwrap();
            out.extend_from_slice(b"audio");
            out
        };
        let narrow = d.join("16.flac");
        fs::write(&narrow, with_bits([0x0a, 0xc4, 0x42, 0xf0])).unwrap();
        let wide = d.join("32.flac");
        fs::write(&wide, with_bits([0x0a, 0xc4, 0x43, 0xf0])).unwrap();
        assert_eq!(crate::lint::flac_bits(&narrow), Some(16));
        assert_eq!(crate::lint::flac_bits(&wide), Some(32));
        assert_eq!(narrowed(&narrow, Some(Path::new("/no/ffmpeg"))), None, "16-bit needs nothing");
        assert_eq!(narrowed(&wide, Some(&d.join("not-ffmpeg"))), None, "no FFmpeg: copied as it is");

        match crate::engine::locate_ffmpeg() {
            Err(_) => eprintln!("FFmpeg not found: the real 32 → 24-bit conversion was not run"),
            Ok(ff) => {
                let real = d.join("real32.flac");
                let made = std::process::Command::new(&ff)
                    .args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i", "sine=f=440:d=1", "-ac", "2"])
                    .args(["-metadata", "TITLE=Wide", "-c:a", "flac", "-sample_fmt", "s32"])
                    .args(["-bits_per_raw_sample", "32", "-strict", "experimental"])
                    .arg(&real)
                    .status()
                    .unwrap();
                assert!(made.success());
                assert_eq!(crate::lint::flac_bits(&real), Some(32));
                let dst = d.join("on-player/real32.flac");
                let (len, tagged) = copy_one(&real, &dst, None).unwrap();
                assert!(!tagged);
                assert_eq!(crate::lint::flac_bits(&dst), Some(24), "the copy is 24-bit");
                assert_eq!(fs::metadata(&dst).unwrap().len(), len);
                let mut f = std::io::BufReader::new(fs::File::open(&dst).unwrap());
                let layout = flac::read_layout(&mut f).unwrap();
                let comments: Vec<u8> =
                    layout.blocks.iter().filter(|b| b.kind == 4).flat_map(|b| b.data.clone()).collect();
                assert!(String::from_utf8_lossy(&comments).contains("TITLE=Wide"), "tags kept");
                assert_eq!(crate::lint::flac_bits(&real), Some(32), "the library's own file is untouched");
            }
        }
        fs::remove_dir_all(&d).unwrap();
    }

    /// A minimal FLAC: signature, a last-block STREAMINFO, then "audio".
    fn flac_bytes(marker: u8) -> Vec<u8> {
        let mut info = vec![0u8; 34];
        info[18] = marker;
        let mut out = flac::encode_metadata(&[], &[flac::Block { kind: 0, data: info }]).unwrap();
        out.extend_from_slice(b"\xff\xf8audio-frames");
        out
    }

    #[test]
    fn a_copy_is_tagged_recorded_and_not_made_twice() {
        let d = tmpdir("copy");
        let (lib, dev) = (d.join("lib"), d.join("dev"));
        fs::create_dir_all(lib.join("Artist")).unwrap();
        fs::create_dir_all(&dev).unwrap();
        fs::write(lib.join("Artist/01.flac"), flac_bytes(1)).unwrap();

        let source = sync::scan_library(&lib).unwrap();
        let volumes = vec![Volume { name: "internal".into(), root: dev.clone(), budget_bytes: 1 << 20 }];
        let mut manifests = vec![Manifest::default()];
        let payload = b"GBPMSTAEMMLW\x01\x00\x80\x00\x00\x00\x00\x04\x42\xc8\x00\x00".to_vec();
        let plan = sync::plan(&source, &volumes, &[DeviceScan::default()], &manifests, &BTreeMap::new(), |_| {
            "flac-key-1".to_string()
        });
        assert_eq!(plan.copies.len(), 1);
        let out =
            apply(&plan, &lib, &volumes, &mut manifests, |_| Some(payload.clone()), false, || false, |_| {}).unwrap();
        assert_eq!((out.copied, out.tagged, out.failed), (1, 1, 0));

        let copied = dev.join("Artist/01.flac");
        let mut f = std::io::BufReader::new(fs::File::open(&copied).unwrap());
        assert_eq!(flac::read_layout(&mut f).unwrap().smfm(), Some(payload.as_slice()), "the copy has no SensMe block");
        assert!(fs::metadata(&copied).unwrap().len() > fs::metadata(lib.join("Artist/01.flac")).unwrap().len());
        assert!(sync::Manifest::path(&dev).exists());
        assert!(!dev.join("Artist/.01.flac.flint-partial").exists(), "a temporary file was left behind");

        // Planning again against the device and the saved manifest: nothing left to do.
        let scans = vec![sync::scan_volume(&dev).unwrap()];
        let manifests = vec![Manifest::load(&dev)];
        let again = sync::plan(&source, &volumes, &scans, &manifests, &BTreeMap::new(), |_| "flac-key-1".to_string());
        assert!(again.copies.is_empty(), "{:?}", again.copies);
        assert!(again.stale_files.is_empty(), "{:?}", again.stale_files);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_sweep_removes_the_file_its_empty_folders_and_its_manifest_row() {
        let d = tmpdir("sweep");
        let dev = d.join("dev");
        fs::create_dir_all(dev.join("Gone/Disc 1")).unwrap();
        fs::write(dev.join("Gone/Disc 1/01.flac"), b"x").unwrap();
        fs::write(dev.join("old.m3u8"), b"Gone/Disc 1/01.flac\n").unwrap();
        let volumes = vec![Volume { name: "internal".into(), root: dev.clone(), budget_bytes: 1 << 20 }];
        let mut manifests = vec![Manifest::default()];
        manifests[0].records.insert(
            "Gone/Disc 1/01.flac".into(),
            Record { source_size: 1, source_mtime: 1, copy_size: 1, tag: String::new() },
        );
        manifests[0]
            .records
            .insert("old.m3u8".into(), Record { source_size: 0, source_mtime: 0, copy_size: 20, tag: String::new() });
        let plan = sync::plan(
            &[],
            &volumes,
            &[sync::scan_volume(&dev).unwrap()],
            &manifests,
            &BTreeMap::new(),
            |_: &SourceFile| String::new(),
        );
        let out = apply(&plan, &d, &volumes, &mut manifests, |_| None, false, || false, |_| {}).unwrap();
        assert_eq!((out.removed, out.failed), (2, 0));
        assert!(!dev.join("Gone").exists(), "empty folders were left behind");
        assert!(!dev.join("old.m3u8").exists());
        assert!(manifests[0].records.is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_playlist_is_written_with_forward_slashes_and_a_dry_run_writes_nothing() {
        let d = tmpdir("playlist");
        let (lib, dev) = (d.join("lib"), d.join("dev"));
        fs::create_dir_all(lib.join("Artist")).unwrap();
        fs::create_dir_all(&dev).unwrap();
        fs::write(lib.join("Artist/01.flac"), flac_bytes(2)).unwrap();
        let source = sync::scan_library(&lib).unwrap();
        let volumes = vec![Volume { name: "internal".into(), root: dev.clone(), budget_bytes: 1 << 20 }];
        let mut playlists = BTreeMap::new();
        playlists.insert("mix.m3u8".to_string(), vec!["Artist/01.flac".to_string()]);
        let mut manifests = vec![Manifest::default()];
        let plan = sync::plan(&source, &volumes, &[DeviceScan::default()], &manifests, &playlists, |_| String::new());

        assert_eq!(playlists_to_write(&plan, &volumes), vec!["mix.m3u8".to_string()]);
        let dry = apply(&plan, &lib, &volumes, &mut manifests, |_| None, true, || false, |_| {}).unwrap();
        assert_eq!((dry.copied, dry.playlists), (1, 1));
        assert!(!dev.join("Artist/01.flac").exists(), "a dry run wrote a file");
        assert!(!dev.join("mix.m3u8").exists(), "a dry run wrote a playlist");
        assert!(manifests[0].records.is_empty());

        apply(&plan, &lib, &volumes, &mut manifests, |_| None, false, || false, |_| {}).unwrap();
        assert_eq!(fs::read_to_string(dev.join("mix.m3u8")).unwrap(), "Artist/01.flac\n");
        assert!(manifests[0].records.contains_key("mix.m3u8"), "the playlist is Flint's to sweep later");
        // A second run leaves an unchanged playlist alone.
        assert!(playlists_to_write(&plan, &volumes).is_empty());
        let out = apply(&plan, &lib, &volumes, &mut manifests, |_| None, false, || false, |_| {}).unwrap();
        assert_eq!(out.playlists, 0);
        fs::remove_dir_all(&d).unwrap();
    }

    /// Stop means stop: the window's Stop button used to be drawn during a copy and change nothing
    /// but the closing sentence. The copy in hand finishes, the rest wait, no playlist is written
    /// that could name a track that is not there yet, and the manifest remembers what did arrive.
    #[test]
    fn a_stop_leaves_the_rest_for_next_time_and_remembers_what_was_copied() {
        let d = tmpdir("stop");
        let (lib, dev) = (d.join("lib"), d.join("dev"));
        fs::create_dir_all(lib.join("Artist")).unwrap();
        fs::create_dir_all(&dev).unwrap();
        for n in 1..=3u8 {
            fs::write(lib.join(format!("Artist/0{n}.flac")), flac_bytes(n)).unwrap();
        }
        let source = sync::scan_library(&lib).unwrap();
        let volumes = vec![Volume { name: "internal".into(), root: dev.clone(), budget_bytes: 1 << 20 }];
        let mut playlists = BTreeMap::new();
        playlists.insert("mix.m3u8".to_string(), vec!["Artist/01.flac".to_string(), "Artist/03.flac".to_string()]);
        let mut manifests = vec![Manifest::default()];
        let plan = sync::plan(&source, &volumes, &[DeviceScan::default()], &manifests, &playlists, |_| String::new());
        assert_eq!(plan.copies.len(), 3);

        let asked = std::cell::Cell::new(0);
        let stop_after_one = || {
            asked.set(asked.get() + 1);
            asked.get() > 1
        };
        let out = apply(&plan, &lib, &volumes, &mut manifests, |_| None, false, stop_after_one, |_| {}).unwrap();
        assert!(out.stopped);
        assert_eq!((out.copied, out.playlists, out.failed), (1, 0, 0));
        assert!(dev.join("Artist/01.flac").is_file());
        assert!(!dev.join("Artist/02.flac").exists(), "a copy was made after the stop");
        assert!(!dev.join("mix.m3u8").exists(), "a playlist was written for tracks that are not there");
        assert_eq!(Manifest::load(&dev).records.keys().collect::<Vec<_>>(), vec!["Artist/01.flac"]);

        // The next run picks up where this one stopped.
        let scans = vec![sync::scan_volume(&dev).unwrap()];
        let again = sync::plan(&source, &volumes, &scans, &[Manifest::load(&dev)], &playlists, |_| String::new());
        assert_eq!(
            again.copies.iter().map(|c| c.rel.as_str()).collect::<Vec<_>>(),
            vec!["Artist/02.flac", "Artist/03.flac"]
        );
        fs::remove_dir_all(&d).unwrap();
    }

    /// A plain copy that fails takes its temporary file with it, like the tagging copies do. The
    /// name starts with a dot, so nothing would ever have found it again.
    #[test]
    fn a_failed_plain_copy_leaves_no_temporary_file() {
        let d = tmpdir("failed-copy");
        fs::write(d.join("src.flac"), b"audio").unwrap();
        // A non-empty folder where the copy has to land: the rename onto it fails.
        fs::create_dir_all(d.join("dst.flac/inside")).unwrap();
        assert!(copy_plain(&d.join("src.flac"), &d.join("dst.flac")).is_err());
        assert!(!d.join(".dst.flac.flint-partial").exists(), "the temporary file was left behind");
        fs::remove_dir_all(&d).unwrap();
    }

    /// exFAT and FAT find `The Album` when asked for `the album` and keep the old capitals, so a
    /// folder kept alive by its cover art was read back under the old name and copied again on
    /// every sync. Says nothing on a case-sensitive disk; CI's Windows job is where it bites.
    #[test]
    fn a_folder_renamed_only_in_its_capitals_takes_the_new_name() {
        let d = tmpdir("capitals");
        let (lib, card) = (d.join("lib"), d.join("card"));
        fs::create_dir_all(lib.join("the album")).unwrap();
        fs::create_dir_all(card.join("The Album")).unwrap();
        fs::write(lib.join("the album/1.mp3"), b"song").unwrap();
        fs::write(card.join("The Album/cover.jpg"), b"art").unwrap();
        let copy = Copy {
            rel: "the album/1.mp3".into(),
            volume: 0,
            source_size: 4,
            source_mtime: 0,
            tag: String::new(),
            extra_bytes: 4,
        };
        let plan = Plan { copies: vec![copy], ..Plan::default() };
        let volumes = [Volume { name: "card".into(), root: card.clone(), budget_bytes: 1000 }];
        let mut manifests = [Manifest::default()];
        apply(&plan, &lib, &volumes, &mut manifests, |_| None, false, || false, |_| {}).unwrap();
        let names: Vec<String> =
            fs::read_dir(&card).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        assert!(names.iter().any(|n| n == "the album"), "{names:?}");
        assert_eq!(fs::read(card.join("the album/1.mp3")).unwrap(), b"song");
        fs::remove_dir_all(&d).unwrap();
    }
}
