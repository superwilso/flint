//! Match the index against a scan of the player's drives, and publish into one of two slots so the
//! reader never sees half a transfer.

use crate::hash::{adler32, hex};
use crate::index::{self, Id, Row};
use crate::{cancelled, report, shown};
use flint_core::cache;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{self, Read};
use std::path::Path;

const MAX_MAP: usize = 8 << 20;

/// One file a scan found under a drive's MUSIC folder.
pub struct Found {
    /// 0 internal, 1 card.
    pub volume: u8,
    pub size: u64,
    /// Flint's content key.
    pub key: String,
    /// Relative to MUSIC, with `/`.
    pub name: String,
}

/// Where each recording of the index lives: (volume, name, size), in scan order.
pub type Locations = BTreeMap<Id, Vec<(u8, String, u64)>>;
/// Output key of a verified conversion → the identities of its sources.
pub type Pairs = HashMap<String, HashSet<Id>>;

pub enum Action<'a> {
    Preview {
        seed: Option<&'a str>,
    },
    /// Write the private page into the pairs file's folder.
    Explore {
        library: &'a Path,
    },
    Send {
        internal: &'a Path,
        sd: Option<&'a Path>,
        apply: bool,
    },
}

/// `flint moods preview` and `send`. The index is checked before the (long) scan is asked for.
pub fn run(
    index: &Path,
    pairs: &Path,
    action: Action,
    scan: impl FnOnce() -> Result<Vec<Found>, String>,
    stop: Option<&Path>,
) -> Result<(), String> {
    if fs::metadata(index).map_err(shown(index))?.len() > index::MAX_INDEX {
        return Err("Oversized index".into());
    }
    let raw = fs::read(index).map_err(shown(index))?;
    let rows = index::parse(&raw)?;
    let conversions = read_pairs(pairs)?;
    let (locations, total) = matches(scan()?, &rows, &conversions)?;
    let placed: usize = locations.values().map(Vec::len).sum();
    let (all, left) = (rows.len(), total - placed);
    let (of, unmatched) = (flint_core::plural(all), flint_core::plural(left));
    println!("{}/{all} recording{of} matched, {left} unmatched file{unmatched}", locations.len());
    match action {
        Action::Explore { library } => {
            let directory = pairs.parent().ok_or("missing cache folder")?;
            fs::create_dir_all(directory).map_err(shown(directory))?;
            let path = directory.join("explore.html");
            atomic(&path, &report::page(library, &rows, &locations)?).map_err(shown(&path))?;
            // It holds absolute file paths.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(shown(&path))?;
            }
            println!("Open {}", path.display());
        }
        Action::Preview { seed } => {
            for (title, ids) in report::lists(&rows, &locations, seed)? {
                println!("\n{title} ({})", ids.len());
                for id in ids {
                    println!("{} {}", hex(&id), locations[&id][0].1);
                }
            }
        }
        Action::Send { internal, sd, apply } => {
            if locations.is_empty() {
                return Err("No matching recordings. Previous transfer preserved.".into());
            }
            let token = sd.map_or(Ok("-".into()), |sd| card_token(sd, false))?;
            let mut mapping = manifest(&raw, &token, &locations)?;
            println!("{} index bytes + {} map bytes", raw.len(), mapping.len());
            if !apply {
                println!("Preview only. Add --apply to send.");
                return Ok(());
            }
            if let Some(sd) = sd {
                mapping = manifest(&raw, &card_token(sd, true)?, &locations)?;
            }
            publish(internal, &raw, &mapping, stop)?;
            println!("Moods transferred and verified");
        }
    }
    Ok(())
}

fn read_pairs(path: &Path) -> Result<Pairs, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(shown(path)(e)),
    };
    let mut pairs = Pairs::new();
    for line in text.lines() {
        match line.split('\t').collect::<Vec<_>>()[..] {
            [source, output] => pairs.entry(output.into()).or_default().insert(index::recording_id(source)),
            _ => return Err("Damaged conversion list".into()),
        };
    }
    Ok(pairs)
}

/// The indexed recordings the scan found, and how many files it saw. A direct match wins over a
/// conversion pair, and an ambiguous pair matches nothing.
pub fn matches(found: Vec<Found>, rows: &BTreeMap<Id, Row>, pairs: &Pairs) -> Result<(Locations, usize), String> {
    let mut locations = Locations::new();
    let mut seen = HashSet::new();
    for f in found {
        if f.volume > 1
            || f.name.contains(['\\', ':', '\0', '\r', '\n'])
            || f.name.split('/').any(|p| matches!(p, "" | "." | ".."))
            || f.size == 0
        {
            return Err("Invalid location".into());
        }
        // ponytail: upper then lower stands in for Unicode case folding (it differs for ẞ only).
        if !seen.insert((f.volume, f.name.to_uppercase().to_lowercase())) {
            return Err("Ambiguous path".into());
        }
        let mut id = index::recording_id(&f.key);
        if !rows.contains_key(&id) {
            if let Some(sources) = pairs.get(&f.key).filter(|s| s.len() == 1) {
                id = *sources.iter().next().expect("one");
            }
        }
        if rows.contains_key(&id) {
            locations.entry(id).or_default().push((f.volume, f.name, f.size));
        }
    }
    Ok((locations, seen.len()))
}

/// The card's identity, from its marker or newly made; written only when `create` is set.
pub fn card_token(root: &Path, create: bool) -> Result<String, String> {
    let marker = root.join("cinder_moods.id");
    if marker.is_symlink() {
        return Err("Unexpected card marker".into());
    }
    if !marker.exists() {
        let token = hex(&random().map_err(|e| format!("no random numbers from the system: {e}"))?);
        if create {
            atomic(&marker, token.as_bytes()).map_err(shown(&marker))?;
        }
        return Ok(token);
    }
    if fs::metadata(&marker).map_err(shown(&marker))?.len() != 32 {
        return Err("Invalid card marker".into());
    }
    let token = fs::read_to_string(&marker).map_err(shown(&marker))?;
    if !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid card marker".into());
    }
    Ok(token)
}

#[cfg(not(windows))]
fn random() -> io::Result<[u8; 16]> {
    let mut bytes = [0; 16];
    fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(windows)]
fn random() -> io::Result<[u8; 16]> {
    #[link(name = "bcrypt")]
    extern "system" {
        fn BCryptGenRandom(algorithm: *mut std::ffi::c_void, buffer: *mut u8, len: u32, flags: u32) -> i32;
    }
    const USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    let mut bytes = [0; 16];
    // SAFETY: the buffer is 16 writable bytes, and a null algorithm is what the flag asks for.
    match unsafe { BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), 16, USE_SYSTEM_PREFERRED_RNG) } {
        0 => Ok(bytes),
        status => Err(io::Error::other(format!("BCryptGenRandom {status:#x}"))),
    }
}

/// The checksummed UTF-8 map the player reads beside the index.
pub fn manifest(raw: &[u8], token: &str, locations: &Locations) -> Result<Vec<u8>, String> {
    let mut body = String::new();
    for (id, places) in locations {
        let mut places: Vec<_> = places.iter().collect();
        places.sort();
        for (volume, name, size) in places {
            body.push_str(&format!("{}\t{volume}\t{size}\t{name}\n", hex(id)));
        }
    }
    let header = format!("CMAP001\t{}\t{token}\t{}\n", adler32(raw), adler32(body.as_bytes()));
    let data = (header + &body).into_bytes();
    if data.len() > MAX_MAP {
        return Err("Location map too large".into());
    }
    Ok(data)
}

fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if path.is_symlink() {
        return Err(io::Error::other("Unexpected symbolic link"));
    }
    cache::write_atomic(path, data)
}

/// Write and verify both inactive files before switching the reader.
pub fn publish(root: &Path, raw: &[u8], mapping: &[u8], stop: Option<&Path>) -> Result<(), String> {
    publish_with(root, raw, mapping, stop, atomic)
}

/// `write` is [`atomic`] except in the test that pulls the drive out half way.
fn publish_with(
    root: &Path,
    raw: &[u8],
    mapping: &[u8],
    stop: Option<&Path>,
    mut write: impl FnMut(&Path, &[u8]) -> io::Result<()>,
) -> Result<(), String> {
    let home = root.join("cinder_moods");
    if home.is_symlink() {
        return Err("Unexpected symbolic link".into());
    }
    match fs::create_dir(&home) {
        Err(e) if !(e.kind() == io::ErrorKind::AlreadyExists && home.is_dir()) => return Err(shown(&home)(e)),
        _ => {}
    }
    let selector = home.join("current");
    if selector.is_symlink() || (selector.exists() && fs::metadata(&selector).map_err(shown(&selector))?.len() != 1) {
        return Err("Unknown Moods selector".into());
    }
    let slot = match selector.exists().then(|| fs::read(&selector)).transpose().map_err(shown(&selector))?.as_deref() {
        None | Some(b"b") => "a",
        Some(b"a") => "b",
        Some(_) => return Err("Unknown Moods selector".into()),
    };
    cancelled(stop)?;
    let files = [(".mood", b"CMOOD001".as_slice(), raw), (".map", b"CMAP001", mapping)]
        .map(|(ext, signature, data)| (home.join(format!("{slot}{ext}")), signature, data));
    for (path, signature, _) in &files {
        if path.is_symlink() {
            return Err("Unexpected symbolic link".into());
        }
        if path.exists() {
            let mut head = Vec::new();
            let old = fs::File::open(path).map_err(shown(path))?;
            old.take(signature.len() as u64).read_to_end(&mut head).map_err(shown(path))?;
            if head != *signature {
                return Err("Unrecognised file in Moods folder".into());
            }
        }
    }
    for (path, _, data) in &files {
        write(path, data).map_err(shown(path))?;
        if fs::read(path).map_err(shown(path))? != *data {
            return Err("Transfer verification failed".into());
        }
    }
    cancelled(stop)?;
    write(&selector, slot.as_bytes()).map_err(shown(&selector))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(volume: u8, key: &str, name: &str) -> Found {
        Found { volume, size: 42, key: key.into(), name: name.into() }
    }

    fn one_row() -> BTreeMap<Id, Row> {
        BTreeMap::from([(index::recording_id("0"), Row { scores: [0; 6], vector: [127; 128] })])
    }

    #[test]
    fn conversion_and_ambiguous_paths() {
        let id = index::recording_id("0");
        let rows = one_row();
        let scan = || vec![found(1, "converted", "A/音.mp3")];
        let pairs = |sources: &[&str]| {
            Pairs::from([("converted".into(), sources.iter().map(|s| index::recording_id(s)).collect())])
        };
        assert!(matches(scan(), &rows, &Pairs::new()).unwrap().0.is_empty());
        assert!(matches(scan(), &rows, &pairs(&["0"])).unwrap().0.contains_key(&id));
        assert!(matches(scan(), &rows, &pairs(&["0", "other"])).unwrap().0.is_empty());
        for name in ["../x", "", "/x", "a//x", "a/./x", "a\\x", "C:/x", "a\0x", "a\nx"] {
            assert!(matches(vec![found(0, "0", name)], &rows, &Pairs::new()).is_err(), "{name:?}");
        }
        assert!(matches(vec![found(2, "0", "x")], &rows, &Pairs::new()).is_err());
        assert!(matches(vec![Found { size: 0, ..found(0, "0", "x") }], &rows, &Pairs::new()).is_err());
        let twice = vec![found(1, "0", "a/Å.mp3"), found(1, "converted", "A/å.MP3")];
        assert_eq!(matches(twice, &rows, &Pairs::new()).unwrap_err(), "Ambiguous path");
        let both = vec![found(0, "0", "a"), found(1, "0", "a")];
        assert_eq!(matches(both, &rows, &Pairs::new()).unwrap().0[&id].len(), 2);
    }

    #[test]
    fn the_map_is_sorted_and_bounded() {
        let places = vec![(1, "a".to_string(), 3), (0, "b".to_string(), 2)];
        let map = manifest(b"raw", "-", &Locations::from([([1; 16], places)])).unwrap();
        let body = format!("{0}\t0\t2\tb\n{0}\t1\t3\ta\n", "01".repeat(16));
        let text = format!("CMAP001\t{}\t-\t{}\n{body}", adler32(b"raw"), adler32(body.as_bytes()));
        assert_eq!(map, text.into_bytes());
        let long = vec![(0, "x".repeat(MAX_MAP), 1)];
        assert_eq!(manifest(b"", "-", &Locations::from([([1; 16], long)])).unwrap_err(), "Location map too large");
    }

    #[test]
    fn the_card_marker() {
        let root = crate::tmpdir("marker");
        let first = card_token(&root, false).unwrap();
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0, "a dry run wrote");
        let token = card_token(&root, true).unwrap();
        assert!(token.len() == 32 && token != first);
        assert_eq!(card_token(&root, false).unwrap(), token);
        for bad in ["short".to_string(), "g".repeat(32), "0".repeat(33)] {
            fs::write(root.join("cinder_moods.id"), bad).unwrap();
            assert_eq!(card_token(&root, true).unwrap_err(), "Invalid card marker");
        }
        #[cfg(unix)]
        {
            fs::remove_file(root.join("cinder_moods.id")).unwrap();
            std::os::unix::fs::symlink(root.join("elsewhere"), root.join("cinder_moods.id")).unwrap();
            assert_eq!(card_token(&root, true).unwrap_err(), "Unexpected card marker");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn both_files_are_in_place_before_the_selector_moves() {
        let root = crate::tmpdir("publish");
        let (raw, map) = (b"CMOOD001 index".as_slice(), b"CMAP001 map".as_slice());
        let home = root.join("cinder_moods");
        let active = home.join("current");
        publish(&root, raw, map, None).unwrap();
        assert_eq!(fs::read(&active).unwrap(), b"a");

        let mut order = Vec::new();
        publish_with(&root, raw, map, None, |path, data| {
            order.push(path.file_name().unwrap().to_str().unwrap().to_string());
            atomic(path, data)
        })
        .unwrap();
        assert_eq!(order, ["b.mood", "b.map", "current"]);
        fs::write(&active, b"a").unwrap();

        // The drive goes away at the second file, or a file reads back wrong.
        let gone = publish_with(&root, raw, map, None, |path, data| {
            if path.ends_with("b.map") {
                return Err(io::Error::other("drive gone"));
            }
            atomic(path, data)
        });
        assert!(gone.unwrap_err().contains("drive gone"));
        let short = publish_with(&root, raw, map, None, |path, data| atomic(path, &data[..data.len() - 1]));
        assert_eq!(short.unwrap_err(), "Transfer verification failed");
        assert_eq!(fs::read(&active).unwrap(), b"a");
        assert_eq!(fs::read(home.join("a.map")).unwrap(), map);

        // Cancel, before anything and between the files and the selector.
        let none = publish_with(&root, raw, map, Some(&active), |_, _| unreachable!("wrote after cancel"));
        assert_eq!(none.unwrap_err(), "Cancelled");
        let stop = root.join("stop");
        let late = publish_with(&root, raw, map, Some(&stop), |path, data| {
            fs::write(&stop, []).unwrap();
            atomic(path, data)
        });
        assert_eq!(late.unwrap_err(), "Cancelled");
        assert_eq!(fs::read(&active).unwrap(), b"a");

        publish(&root, raw, map, None).unwrap();
        assert_eq!(fs::read(&active).unwrap(), b"b");
        fs::write(home.join("a.map"), b"unrelated").unwrap();
        assert_eq!(publish(&root, raw, map, None).unwrap_err(), "Unrecognised file in Moods folder");
        assert_eq!(fs::read(&active).unwrap(), b"b");
        assert_eq!(fs::read(home.join("a.map")).unwrap(), b"unrelated");
        for bad in [b"c".as_slice(), b"ab", b""] {
            fs::write(&active, bad).unwrap();
            assert_eq!(publish(&root, raw, map, None).unwrap_err(), "Unknown Moods selector");
        }
        #[cfg(unix)]
        {
            fs::remove_file(&active).unwrap();
            std::os::unix::fs::symlink(home.join("a.map"), home.join("a.mood.link")).unwrap();
            fs::rename(home.join("a.mood.link"), home.join("a.mood")).unwrap();
            assert_eq!(publish(&root, raw, map, None).unwrap_err(), "Unexpected symbolic link");
            fs::rename(&home, root.join("real")).unwrap();
            std::os::unix::fs::symlink(root.join("real"), &home).unwrap();
            assert_eq!(publish(&root, raw, map, None).unwrap_err(), "Unexpected symbolic link");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_bad_index_is_refused_before_the_scan() {
        let root = crate::tmpdir("run");
        let index = root.join("a.mood");
        fs::write(&index, b"junk").unwrap();
        let go = |action| {
            run(&index, &root.join("pairs"), action, || unreachable!("scanned for a bad index"), None).unwrap_err()
        };
        assert_eq!(go(Action::Preview { seed: None }), "Incomplete index");
        fs::File::create(&index).unwrap().set_len(index::MAX_INDEX + 1).unwrap();
        assert_eq!(go(Action::Preview { seed: None }), "Oversized index");
        fs::write(root.join("pairs"), "no tab\n").unwrap();
        assert_eq!(read_pairs(&root.join("pairs")).unwrap_err(), "Damaged conversion list");
        fs::remove_dir_all(root).unwrap();
    }
}
