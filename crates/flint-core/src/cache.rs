//! The analysis cache: each track's SMFMF result, kept by Flint and never inside the music files.
//!
//! Layout, under the cache directory:
//!
//! ```text
//! index.tsv              key \t size \t mtime \t engine \t bpm \t bytes \t path
//! blobs/<key>.smfmf      the engine's result for that audio
//! ```
//!
//! **The key is the audio, not the file.** A FLAC's STREAMINFO already holds the MD5 of its decoded
//! samples, so its key costs one metadata read; an MP3's is a hash of the bytes between its ID3v2 tag
//! and any ID3v1 tag. Retagging, renaming or moving a track therefore finds its old result. The
//! `(path, size, mtime)` columns are only the fast path that avoids reading an MP3 twice.
//!
//! The index is rewritten whole, through a temporary file and a rename, so an interrupted scan
//! leaves the previous index intact; blobs are written the same way before their line is added.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::{flac, id3};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub key: String,
    pub size: u64,
    pub mtime: i64,
    pub engine: String,
    pub bpm: Option<f32>,
    pub bytes: usize,
    pub path: String,
}

pub struct Cache {
    dir: PathBuf,
    by_key: HashMap<String, Entry>,
    by_path: HashMap<String, String>,
}

/// Where Flint keeps its data when not told otherwise.
pub fn default_dir() -> PathBuf {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("Flint");
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("flint");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/flint")
}

/// 64-bit FNV-1a. Not cryptographic; it only has to tell a few thousand tracks apart.
fn fnv1a(mut r: impl Read, mut len: u64) -> io::Result<u64> {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut buf = vec![0u8; 1 << 16];
    while len > 0 {
        let want = buf.len().min(usize::try_from(len).unwrap_or(usize::MAX));
        let n = r.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        for &b in &buf[..n] {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        len -= n as u64;
    }
    Ok(h)
}

/// The audio's identity, or `None` for a file Flint does not handle.
pub fn content_key(path: &Path) -> io::Result<Option<String>> {
    let mut f = BufReader::new(File::open(path)?);
    if let Ok(layout) = flac::read_some(&mut f, |kind| kind == 0) {
        let info = &layout.blocks[0].data;
        if info.len() == 34 {
            let md5 = &info[18..34];
            // 36-bit total-samples count: the low 4 bits of byte 13, then bytes 14..18.
            let samples =
                (u64::from(info[13] & 0x0f) << 32) | u64::from(u32::from_be_bytes(info[14..18].try_into().expect("4")));
            if md5.iter().any(|&b| b != 0) {
                let hex: String = md5.iter().map(|b| format!("{b:02x}")).collect();
                return Ok(Some(format!("flac-{hex}-{samples}")));
            }
        }
        // No MD5 recorded by the encoder: hash the frames instead.
        let len = f.get_ref().metadata()?.len().saturating_sub(layout.audio_offset);
        f.seek(SeekFrom::Start(layout.audio_offset))?;
        return Ok(Some(format!("flacraw-{:016x}-{len}", fnv1a(&mut f, len)?)));
    }
    f.seek(SeekFrom::Start(0))?;
    let Some((start, len)) = mp3_audio_span(&mut f)? else { return Ok(None) };
    f.seek(SeekFrom::Start(start))?;
    Ok(Some(format!("mp3-{:016x}-{len}", fnv1a(&mut f, len)?)))
}

/// Where an MP3's audio starts and how long it is: past the ID3v2 tag, short of any ID3v1 tag.
/// `None` when the file does not start its audio with an MPEG frame sync. Cheap — two small
/// reads — so two files can be told apart by length before either is hashed.
pub fn mp3_audio_span<R: Read + Seek>(f: &mut R) -> io::Result<Option<(u64, u64)>> {
    let start = match id3::read_tag(f) {
        Ok(Some(tag)) => tag.total_len as u64,
        Ok(None) => 0,
        Err(_) => return Ok(None),
    };
    let total = f.seek(SeekFrom::End(0))?;
    let mut end = total;
    if total >= start + 128 {
        f.seek(SeekFrom::Start(total - 128))?;
        let mut tag = [0u8; 3];
        f.read_exact(&mut tag)?;
        if &tag == b"TAG" {
            end -= 128;
        }
    }
    f.seek(SeekFrom::Start(start))?;
    let mut head = [0u8; 2];
    if f.read_exact(&mut head).is_err() || !(head[0] == 0xff && head[1] & 0xe0 == 0xe0) {
        return Ok(None);
    }
    Ok(Some((start, end - start)))
}

/// Is `b` the same file as `a`, without reading all of it? The same size, the same audio
/// ([`content_key`]), and the same bytes ahead of the audio and in the last 128 (the tags: a
/// FLAC's metadata, an MP3's ID3v2 and ID3v1). Equal tags matter as much as equal audio: the player
/// shows what the file says. A FLAC costs its metadata twice; an MP3's key reads its audio.
pub fn same_file(a: &Path, b: &Path) -> io::Result<bool> {
    let len = fs::metadata(a)?.len();
    if fs::metadata(b)?.len() != len {
        return Ok(false);
    }
    let (Some(ka), Some(kb)) = (content_key(a)?, content_key(b)?) else { return Ok(false) };
    if ka != kb {
        return Ok(false);
    }
    let mut f = BufReader::new(File::open(a)?);
    let start = match flac::read_layout(&mut f) {
        Ok(layout) => layout.audio_offset,
        Err(_) => {
            f.seek(SeekFrom::Start(0))?;
            mp3_audio_span(&mut f)?.map_or(0, |(start, _)| start)
        }
    };
    let tail = len.min(128);
    let bytes = |path: &Path, at: u64, n: u64| -> io::Result<Vec<u8>> {
        let mut f = File::open(path)?;
        f.seek(SeekFrom::Start(at))?;
        let mut buf = vec![0; usize::try_from(n).unwrap_or(usize::MAX)];
        f.read_exact(&mut buf)?;
        Ok(buf)
    };
    Ok(bytes(a, 0, start)? == bytes(b, 0, start)? && bytes(a, len - tail, tail)? == bytes(b, len - tail, tail)?)
}

pub fn stat(path: &Path) -> io::Result<(u64, i64)> {
    let m = fs::metadata(path)?;
    let mtime = m.modified()?.duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    Ok((m.len(), mtime))
}

/// Temporary file, fsync, rename. The temporary name is the target's with `.partial` for its
/// extension, so two writers must not share a stem at the same time.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("partial");
    // A leftover, or a link planted under this name, is removed and never written through.
    let _ = fs::remove_file(&tmp);
    let written = File::options().write(true).create_new(true).open(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    let done = written.and_then(|()| fs::rename(&tmp, path));
    if done.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    done
}

pub(crate) fn clean(field: &str) -> String {
    field.replace(['\t', '\n', '\r'], " ")
}

impl Cache {
    pub fn open(dir: &Path) -> io::Result<Cache> {
        fs::create_dir_all(dir.join("blobs"))?;
        let mut c = Cache { dir: dir.to_path_buf(), by_key: HashMap::new(), by_path: HashMap::new() };
        let index = dir.join("index.tsv");
        if index.exists() {
            for line in BufReader::new(File::open(index)?).lines() {
                let line = line?;
                let f: Vec<&str> = line.splitn(7, '\t').collect();
                if f.len() != 7 {
                    continue;
                }
                let (Ok(size), Ok(mtime), Ok(bytes)) = (f[1].parse(), f[2].parse(), f[5].parse()) else { continue };
                let e = Entry {
                    key: f[0].to_string(),
                    size,
                    mtime,
                    engine: f[3].to_string(),
                    bpm: f[4].parse().ok(),
                    bytes,
                    path: f[6].to_string(),
                };
                if c.blob_path(&e.key).exists() {
                    c.by_path.insert(e.path.clone(), e.key.clone());
                    c.by_key.insert(e.key.clone(), e);
                }
            }
        }
        Ok(c)
    }

    fn blob_path(&self, key: &str) -> PathBuf {
        self.dir.join("blobs").join(format!("{key}.smfmf"))
    }

    pub fn len(&self) -> usize {
        self.by_key.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }

    /// The key for `path` if its size and mtime still match what the cache recorded.
    pub fn fast_key(&self, path: &str, size: u64, mtime: i64) -> Option<&str> {
        let key = self.by_path.get(path)?;
        let e = self.by_key.get(key)?;
        (e.size == size && e.mtime == mtime).then_some(key.as_str())
    }

    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.by_key.get(key)
    }

    /// The key of `path`'s cached result, or `None` when the cache has none for its audio.
    ///
    /// The `(path, size, mtime)` fast path first — one `stat` — and the content key only when that
    /// misses. The sync planner asks this of every track on every plan, and Copy plans again: a
    /// content key is a hash of an MP3's whole audio, so going straight to it read the entire MP3
    /// library twice per sync to find keys the index already held.
    pub fn cached_key(&self, path: &Path) -> Option<String> {
        if let Ok((size, mtime)) = stat(path) {
            if let Some(key) = self.fast_key(&path.to_string_lossy(), size, mtime) {
                return Some(key.to_string());
            }
        }
        if !self.may_hold(path) {
            return None;
        }
        match content_key(path) {
            Ok(Some(key)) if self.by_key.contains_key(&key) => Some(key),
            _ => None,
        }
    }

    /// Could the cache hold `path`'s audio? An MP3's key is a hash of all of it, and says its
    /// length: with no entry that long, there is no need to read the file to know.
    // ponytail: a walk of the index for each uncached MP3; a set of lengths if that ever shows.
    fn may_hold(&self, path: &Path) -> bool {
        let mp3 = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
        if !mp3 {
            return true;
        }
        let span = File::open(path).ok().and_then(|f| mp3_audio_span(&mut BufReader::new(f)).ok().flatten());
        span.is_some_and(|(_, len)| {
            let tail = format!("-{len}");
            self.by_key.keys().any(|k| k.starts_with("mp3-") && k.ends_with(&tail))
        })
    }

    pub fn blob(&self, key: &str) -> io::Result<Vec<u8>> {
        fs::read(self.blob_path(key))
    }

    /// Record a result. The blob is on disk before this returns; call `save` to persist the index.
    pub fn put(&mut self, entry: Entry, smfmf: &[u8]) -> io::Result<()> {
        write_atomic(&self.blob_path(&entry.key), smfmf)?;
        self.by_path.insert(entry.path.clone(), entry.key.clone());
        self.by_key.insert(entry.key.clone(), entry);
        Ok(())
    }

    /// Point `path` at an already-cached key (the same audio seen under a new name).
    pub fn alias(&mut self, key: &str, path: &str, size: u64, mtime: i64) {
        if let Some(e) = self.by_key.get_mut(key) {
            e.path = path.to_string();
            e.size = size;
            e.mtime = mtime;
            self.by_path.insert(path.to_string(), key.to_string());
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let mut entries: Vec<&Entry> = self.by_key.values().collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        let mut out = String::new();
        for e in entries {
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                e.key,
                e.size,
                e.mtime,
                clean(&e.engine),
                e.bpm.map(|b| format!("{b:.2}")).unwrap_or_default(),
                e.bytes,
                clean(&e.path)
            ));
        }
        write_atomic(&self.dir.join("index.tsv"), out.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("flint-cache-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn flac_with(md5: [u8; 16], samples: u64, extra: &[flac::Block]) -> Vec<u8> {
        let mut info = vec![0u8; 34];
        info[13] = ((samples >> 32) & 0x0f) as u8;
        info[14..18].copy_from_slice(&(samples as u32).to_be_bytes());
        info[18..34].copy_from_slice(&md5);
        let mut blocks = vec![flac::Block { kind: 0, data: info }];
        blocks.extend_from_slice(extra);
        let mut f = flac::encode_metadata(&[], &blocks).unwrap();
        f.extend_from_slice(b"\xff\xf8frames");
        f
    }

    #[test]
    fn same_file_wants_the_same_audio_and_the_same_tags() {
        let d = tmpdir("same");
        let (a, b) = (d.join("a.flac"), d.join("b.flac"));
        let tag = |t: &[u8]| [flac::Block { kind: 4, data: t.to_vec() }];
        fs::write(&a, flac_with([7; 16], 99, &tag(b"artist=A"))).unwrap();
        fs::write(&b, flac_with([7; 16], 99, &tag(b"artist=A"))).unwrap();
        assert!(same_file(&a, &b).unwrap());
        // The same length of tag, saying something else: the player would show the old one.
        fs::write(&b, flac_with([7; 16], 99, &tag(b"artist=B"))).unwrap();
        assert!(!same_file(&a, &b).unwrap());
        fs::write(&b, flac_with([8; 16], 99, &tag(b"artist=A"))).unwrap();
        assert!(!same_file(&a, &b).unwrap(), "other audio");
        fs::write(&b, flac_with([7; 16], 99, &tag(b"artist=AA"))).unwrap();
        assert!(!same_file(&a, &b).unwrap(), "another size");
        // An MP3 with an ID3v1 tag: same audio, the last 128 bytes differ.
        let (m, n) = (d.join("m.mp3"), d.join("n.mp3"));
        let v1 = |title: &[u8]| {
            let mut f = b"\xff\xfb\x90\x64some-mpeg-frames".to_vec();
            let mut t = b"TAG".to_vec();
            t.extend_from_slice(title);
            t.resize(128, b' ');
            f.extend_from_slice(&t);
            f
        };
        fs::write(&m, v1(b"One")).unwrap();
        fs::write(&n, v1(b"One")).unwrap();
        assert!(same_file(&m, &n).unwrap());
        fs::write(&n, v1(b"Two")).unwrap();
        assert!(!same_file(&m, &n).unwrap());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_flac_key_ignores_tags_and_follows_the_audio() {
        let d = tmpdir("flac");
        let a = d.join("a.flac");
        let b = d.join("b.flac");
        fs::write(&a, flac_with([7; 16], 0x1_2345_6789, &[])).unwrap();
        let comment = flac::Block { kind: 4, data: b"retagged".to_vec() };
        fs::write(&b, flac_with([7; 16], 0x1_2345_6789, &[comment])).unwrap();
        let ka = content_key(&a).unwrap().unwrap();
        assert_eq!(ka, format!("flac-{}-{}", "07".repeat(16), 0x1_2345_6789u64));
        assert_eq!(content_key(&b).unwrap().unwrap(), ka, "a retag changed the key");
        fs::write(&b, flac_with([8; 16], 0x1_2345_6789, &[])).unwrap();
        assert_ne!(content_key(&b).unwrap().unwrap(), ka);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_mp3_key_ignores_id3v2_and_id3v1() {
        let d = tmpdir("mp3");
        let audio = b"\xff\xfb\x90\x64some-mpeg-frames".to_vec();
        let plain = d.join("plain.mp3");
        fs::write(&plain, &audio).unwrap();
        let tagged = d.join("tagged.mp3");
        id3::copy_with_smfmf(&plain, &tagged, b"x").unwrap();
        let mut with_v1 = fs::read(&tagged).unwrap();
        let mut v1 = b"TAG".to_vec();
        v1.resize(128, b' ');
        with_v1.extend_from_slice(&v1);
        let v1_path = d.join("v1.mp3");
        fs::write(&v1_path, with_v1).unwrap();
        let k = content_key(&plain).unwrap().unwrap();
        assert!(k.starts_with("mp3-"));
        assert_eq!(content_key(&tagged).unwrap().unwrap(), k);
        assert_eq!(content_key(&v1_path).unwrap().unwrap(), k);
        fs::write(d.join("junk.mp3"), b"not audio at all").unwrap();
        assert_eq!(content_key(&d.join("junk.mp3")).unwrap(), None);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn entries_survive_a_reopen_and_the_fast_path_checks_size_and_mtime() {
        let d = tmpdir("index");
        let mut c = Cache::open(&d).unwrap();
        let e = Entry {
            key: "flac-ab-1".into(),
            size: 100,
            mtime: 42,
            engine: "1.1.2.643".into(),
            bpm: Some(93.44),
            bytes: 3,
            path: r"C:\Music\A\01 tab	name.flac".into(),
        };
        c.put(e.clone(), b"abc").unwrap();
        c.save().unwrap();
        let c2 = Cache::open(&d).unwrap();
        let path = r"C:\Music\A\01 tab name.flac";
        assert_eq!(c2.len(), 1);
        assert_eq!(c2.fast_key(path, 100, 42), Some("flac-ab-1"));
        assert_eq!(c2.fast_key(path, 101, 42), None);
        assert_eq!(c2.fast_key(path, 100, 43), None);
        assert_eq!(c2.blob("flac-ab-1").unwrap(), b"abc");
        assert_eq!(c2.get("flac-ab-1").unwrap().bpm, Some(93.44));
        fs::remove_dir_all(&d).unwrap();
    }

    /// The planner's question. A path the index knows at its recorded size and mtime is answered
    /// from the index without reading the file; anything else falls back to the audio itself.
    #[test]
    fn cached_key_takes_the_fast_path_and_falls_back_to_the_audio() {
        let d = tmpdir("cached-key");
        let mut c = Cache::open(&d).unwrap();
        // Not decodable as anything: its content key is None, so a hit can only be the fast path.
        let known = d.join("known.mp3");
        fs::write(&known, b"no frames here").unwrap();
        let (size, mtime) = stat(&known).unwrap();
        let entry = |key: &str, path: &Path, size, mtime| Entry {
            key: key.into(),
            size,
            mtime,
            engine: "e".into(),
            bpm: None,
            bytes: 1,
            path: path.to_string_lossy().into_owned(),
        };
        c.put(entry("mp3-fast-1", &known, size, mtime), b"x").unwrap();
        assert_eq!(c.cached_key(&known).as_deref(), Some("mp3-fast-1"));
        fs::write(&known, b"no frames here, and now longer").unwrap();
        assert_eq!(c.cached_key(&known), None, "a changed file must not keep its old key");

        // A real MP3 the index knows under another name: found by its audio.
        let mut audio = vec![0xff, 0xfb, 0x90, 0x64];
        audio.extend(std::iter::repeat_n(0x55, 4000));
        let moved = d.join("moved.mp3");
        fs::write(&moved, &audio).unwrap();
        let key = content_key(&moved).unwrap().unwrap();
        c.put(entry(&key, &d.join("old-name.mp3"), 1, 1), b"y").unwrap();
        assert_eq!(c.cached_key(&moved).as_deref(), Some(key.as_str()));
        assert_eq!(c.cached_key(&d.join("missing.mp3")), None);
        // One no entry is as long as is not read through: its length already says no.
        assert!(c.may_hold(&moved));
        let other = d.join("other.mp3");
        fs::write(&other, [&audio[..], &[0x55]].concat()).unwrap();
        assert!(!c.may_hold(&other));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_index_line_without_its_blob_is_dropped() {
        let d = tmpdir("orphan");
        fs::write(d.join("index.tsv"), "flac-zz-1\t1\t1\te\t\t1\tC:\\x.flac\nbroken line\n").unwrap();
        assert!(Cache::open(&d).unwrap().is_empty());
        fs::remove_dir_all(&d).unwrap();
    }
}
