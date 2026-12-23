//! The six mood lists, Similar songs, and the private page for browsing them.

use crate::index::{Id, Row, NAMES};
use crate::transfer::Locations;
use std::collections::BTreeMap;
use std::path::Path;

const TEMPLATE: &str = include_str!("../../../tools/mood_explore.html");

/// The six lists, or with `seed` (a recording ID) its ten nearest neighbours. Only recordings in
/// `locations` are listed; equal scores stay in ID order.
pub fn lists(
    rows: &BTreeMap<Id, Row>,
    locations: &Locations,
    seed: Option<&str>,
) -> Result<Vec<(&'static str, Vec<Id>)>, String> {
    let available: Vec<(Id, &Row)> =
        rows.iter().filter(|(id, _)| locations.contains_key(*id)).map(|(id, row)| (*id, row)).collect();
    if available.is_empty() {
        return Err("No matches".into());
    }
    if let Some(seed) = seed.filter(|s| !s.is_empty()) {
        let wanted = seed.to_ascii_lowercase();
        let (id, row) = *available
            .iter()
            .find(|(id, _)| crate::hash::hex(id) == wanted)
            .ok_or("Choose a recording in this index")?;
        let dot = |a: &[i8], b: &[i8]| a.iter().zip(b).map(|(&x, &y)| i32::from(x) * i32::from(y)).sum::<i32>();
        let mut near: Vec<(f64, Id)> = available
            .iter()
            .filter(|(other, _)| *other != id)
            .map(|(other, o)| {
                (f64::from(dot(&row.vector, &o.vector)) / f64::from(dot(&o.vector, &o.vector)).sqrt(), *other)
            })
            .collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0));
        return Ok(vec![("Similar songs", near.iter().take(10).map(|n| n.1).collect())]);
    }
    let size = (available.len() / 10).max(10);
    Ok(NAMES
        .iter()
        .enumerate()
        .map(|(n, name)| {
            let mut ranked = available.clone();
            ranked.sort_by_key(|(_, row)| std::cmp::Reverse(row.scores[n]));
            (*name, ranked.iter().take(size).map(|r| r.0).collect())
        })
        .collect())
}

/// JSON as Python writes it (ASCII only), with `<` escaped so no filename can end the script.
fn quote(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' if c != '<' => out.push(c),
            _ => c.encode_utf16(&mut [0; 2]).iter().for_each(|u| out.push_str(&format!("\\u{u:04x}"))),
        }
    }
    out.push('"');
}

fn join<T>(items: impl IntoIterator<Item = T>, mut one: impl FnMut(T, &mut String), out: &mut String) {
    for (i, item) in items.into_iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        one(item, out);
    }
}

fn file_uri(path: &Path) -> Result<String, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    #[cfg(not(windows))]
    let bytes = path.as_os_str().as_encoded_bytes();
    #[cfg(windows)]
    let text = path.to_string_lossy().replace('\\', "/");
    #[cfg(windows)]
    let bytes = text.as_bytes();
    // `file:///C:/…`, `file://server/share/…`, or `file:///home/…`.
    let (mut uri, rest) = match bytes {
        [drive, b':', rest @ ..] if cfg!(windows) => (format!("file:///{}:", *drive as char), rest),
        [b'/', b'/', ..] if cfg!(windows) => ("file:".into(), bytes),
        _ => ("file://".into(), bytes),
    };
    for &b in rest {
        if b.is_ascii_alphanumeric() || b"_.-~/".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    Ok(uri)
}

/// The page: every located recording's name, folder, vector and file address, and the six lists.
pub fn page(library: &Path, rows: &BTreeMap<Id, Row>, locations: &Locations) -> Result<Vec<u8>, String> {
    let order: BTreeMap<&Id, usize> = locations.keys().zip(0..).collect();
    let mixes = lists(rows, locations, None)?;
    let mut data = String::from("{\"tracks\":[");
    let mut tracks = Vec::new();
    for (id, places) in locations {
        let name = &places[0].1;
        let relative = Path::new(name);
        let stem = relative.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let folder = name.rsplit_once('/').map_or(".", |(folder, _)| folder);
        let folder = if cfg!(windows) { folder.replace('/', "\\") } else { folder.to_string() };
        tracks.push((stem, folder, &rows[id].vector, file_uri(&library.join(relative))?));
    }
    join(
        tracks,
        |(stem, folder, vector, uri), out| {
            out.push('[');
            quote(stem, out);
            out.push(',');
            quote(&folder, out);
            out.push_str(",[");
            join(vector, |v, out| out.push_str(&v.to_string()), out);
            out.push_str("],");
            quote(&uri, out);
            out.push(']');
        },
        &mut data,
    );
    data.push_str("],\"mixes\":{");
    join(
        mixes,
        |(name, ids), out| {
            quote(name, out);
            out.push_str(":[");
            join(ids, |id, out| out.push_str(&order[&id].to_string()), out);
            out.push(']');
        },
        &mut data,
    );
    data.push_str("}}");
    // A Windows checkout may have CRLF; the page is the same everywhere.
    Ok(TEMPLATE.replace("\r\n", "\n").replace("DATA_HERE", &data).into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{self, recording_id};

    /// `count` rows whose six scores are their position in key order.
    fn rows(count: usize) -> (BTreeMap<Id, Row>, Locations) {
        let mut keys: Vec<Id> = (0..count).map(|i| recording_id(&i.to_string())).collect();
        keys.sort();
        let file = keys
            .iter()
            .enumerate()
            .map(|(i, key)| {
                let mut row = [0; 140];
                for n in 0..6 {
                    row[2 * n..2 * n + 2].copy_from_slice(&(i as i16).to_le_bytes());
                }
                row[12] = 127;
                (*key, row)
            })
            .collect();
        let rows = index::parse(&index::write(&file)).unwrap();
        let locations = keys.iter().map(|k| (*k, vec![(0, "a/b.mp3".to_string(), 1)])).collect();
        (rows, locations)
    }

    #[test]
    fn ranks_and_seed() {
        for (count, size) in [(4, 4), (23, 10), (384, 38), (5153, 515)] {
            let (rows, locations) = rows(count);
            let keys: Vec<Id> = rows.keys().copied().collect();
            let best: Vec<Id> = keys.iter().rev().take(size).copied().collect();
            let mixes = lists(&rows, &locations, None).unwrap();
            assert_eq!(mixes.iter().map(|m| m.0).collect::<Vec<_>>(), NAMES);
            assert!(mixes.iter().all(|m| m.1 == best));
            // Every vector is the same, so neighbours keep ID order.
            let seed = crate::hash::hex(&keys[0]).to_uppercase();
            let related = lists(&rows, &locations, Some(&seed)).unwrap();
            assert_eq!(related[0].1, keys[1..count.min(11)]);
        }
        let (rows, locations) = rows(4);
        assert!(lists(&rows, &locations, Some("00")).is_err());
        assert!(lists(&rows, &Locations::new(), None).is_err());
    }

    #[test]
    fn a_name_cannot_leave_the_script() {
        let (rows, mut locations) = rows(1);
        locations.values_mut().next().unwrap()[0].1 = "</script>/é \"𝄞\".mp3".into();
        let page = String::from_utf8(page(Path::new("/music"), &rows, &locations).unwrap()).unwrap();
        // The folder is written the way the computer writes paths.
        let slash = if cfg!(windows) { r"\\" } else { "/" };
        assert!(page.contains(&format!(r#"\u00e9 \"\ud834\udd1e\"","\u003c{slash}script>""#)));
        assert_eq!(page.matches("</script>").count(), 1);
        #[cfg(unix)]
        assert!(page.contains("file:///music/%3C/script%3E/%C3%A9%20%22%F0%9D%84%9E%22.mp3"));
    }
}
