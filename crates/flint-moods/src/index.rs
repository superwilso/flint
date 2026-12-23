//! The two binary formats: the player's `.mood` index and the PC's `.vec` cache records.

use crate::hash::{adler32, sha256};
use std::collections::BTreeMap;
use std::io::{self, Read};
use std::path::Path;

/// VE12P001 identifies these exact audio weights, preprocessing and six authored presets.
pub const VERSION: &[u8; 16] = b"CMOOD001VE12P001";
pub const REVISION: &str = "VE12P001";
pub(crate) const MODEL: &str = "8ab03373ced4e37538e43f7a757ee030e62eaa21801bef793e8256fe1496f697";
pub const NAMES: [&str; 6] = ["Calm", "Focus", "Uplifting", "Energetic", "Melancholy", "Dance"];
pub const MAX_ROWS: usize = 32768;
/// The model's embedding length.
pub const DIM: usize = 512;
/// A key, six scores and the 128 leading components.
const ROW: usize = 16 + 6 * 2 + 128;
pub const MAX_INDEX: u64 = (24 + ROW * MAX_ROWS) as u64;
const RECORD: usize = 16 + 16 + DIM * 4 + 32;

pub type Id = [u8; 16];
/// A row without its key, as stored.
pub type Compact = [u8; ROW - 16];

#[derive(Debug, PartialEq)]
pub struct Row {
    pub scores: [i16; 6],
    pub vector: [i8; 128],
}

/// The same audio identity is used by the index and the transfer.
pub fn recording_id(content: &str) -> Id {
    sha256(content.as_bytes())[..16].try_into().expect("16 of 32")
}

/// Read the model file, refusing any other revision. The engine loads these bytes.
pub fn verified_model(path: &Path) -> Result<Vec<u8>, String> {
    let data = std::fs::read(path).map_err(crate::shown(path))?;
    if crate::hash::hex(&sha256(&data)) != MODEL {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("{name} does not match the VE12P001 revision"));
    }
    Ok(data)
}

/// numpy's pairwise summation. A plain loop differs in the last bit for four of the six presets.
fn pairwise(v: &[f64]) -> f64 {
    let n = v.len();
    if n > 128 {
        let half = n / 2 - n / 2 % 8;
        return pairwise(&v[..half]) + pairwise(&v[half..]);
    }
    let mut r = [0.0; 8];
    let (chunks, rest) = v.as_chunks::<8>();
    for chunk in chunks {
        r.iter_mut().zip(chunk).for_each(|(r, x)| *r += x);
    }
    let sum = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
    rest.iter().fold(sum, |a, x| a + x)
}

/// The six preset vectors (`presets.f32`: the f32 data of the authored `presets.npy`), normalised.
pub fn presets() -> Vec<Vec<f64>> {
    include_bytes!("presets.f32")
        .chunks_exact(DIM * 4)
        .map(|row| {
            let v: Vec<f64> = floats(row).iter().map(|&x| f64::from(x)).collect();
            let norm = pairwise(&v.iter().map(|x| x * x).collect::<Vec<_>>()).sqrt();
            v.iter().map(|x| x / norm).collect()
        })
        .collect()
}

pub fn floats(bytes: &[u8]) -> Vec<f32> {
    bytes.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect()
}

/// Summed in order in f32, as the Python worker's BLAS does.
pub fn norm32(v: &[f32]) -> f32 {
    v.iter().fold(0.0f32, |sum, x| sum + x * x).sqrt()
}

/// Rank each mood independently. Keep the 128 leading components for the player's cosine
/// comparison; the full vector stays on the PC.
pub fn compact(v: &[f32], presets: &[Vec<f64>]) -> Result<Compact, String> {
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).fold(0.0, |sum, (x, y)| sum + x * y);
    let mut v: Vec<f64> = v.iter().map(|&x| f64::from(x)).collect();
    let norm = dot(&v, &v).sqrt();
    v.iter_mut().for_each(|x| *x /= norm);
    let peak = v[..128].iter().fold(0.0f64, |peak, x| peak.max(x.abs()));
    if !norm.is_finite() || norm == 0.0 || peak == 0.0 {
        return Err("invalid embedding".into());
    }
    let mut out = [0; ROW - 16];
    let (scores, vector) = out.split_at_mut(12);
    for (slot, preset) in scores.as_chunks_mut::<2>().0.iter_mut().zip(presets) {
        let score = (dot(&v, preset).clamp(-1.0, 1.0) * 32767.0).round_ties_even() as i16;
        slot.copy_from_slice(&score.to_le_bytes());
    }
    for (slot, x) in vector.iter_mut().zip(&v) {
        *slot = (x * 127.0 / peak).round_ties_even() as i8 as u8;
    }
    Ok(out)
}

/// The whole `.mood` file: header, then rows in key order.
pub fn write(rows: &BTreeMap<Id, Compact>) -> Vec<u8> {
    let body: Vec<u8> = rows.iter().flat_map(|(key, row)| key.iter().chain(row).copied()).collect();
    let mut out = VERSION.to_vec();
    out.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    out.extend_from_slice(&adler32(&body).to_le_bytes());
    out.extend(body);
    out
}

pub fn parse(raw: &[u8]) -> Result<BTreeMap<Id, Row>, String> {
    if raw.len() < 24 {
        return Err("Incomplete index".into());
    }
    let word = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().expect("4"));
    let count = word(16) as usize;
    if &raw[..16] != VERSION
        || !(1..=MAX_ROWS).contains(&count)
        || raw.len() != 24 + count * ROW
        || word(20) != adler32(&raw[24..])
    {
        return Err("Wrong revision or corrupt index".into());
    }
    let mut rows = BTreeMap::new();
    let mut previous = [0; 16];
    for row in raw[24..].as_chunks::<ROW>().0 {
        let key: Id = row[..16].try_into().expect("16");
        let scores: [i16; 6] = std::array::from_fn(|i| i16::from_le_bytes([row[16 + 2 * i], row[17 + 2 * i]]));
        let vector: [i8; 128] = std::array::from_fn(|i| row[28 + i] as i8);
        if key <= previous || scores.contains(&i16::MIN) || vector.iter().map(|x| x.unsigned_abs()).max() != Some(127) {
            return Err("Invalid mood row".into());
        }
        rows.insert(key, Row { scores, vector });
        previous = key;
    }
    Ok(rows)
}

/// A `.vec` cache record: revision, key, the full vector, and a SHA-256 of all three.
pub fn record(key: &Id, vector: &[f32]) -> Vec<u8> {
    let mut out = [VERSION.as_slice(), key].concat();
    out.extend(vector.iter().flat_map(|x| x.to_le_bytes()));
    let check = sha256(&out);
    out.extend_from_slice(&check);
    out
}

/// The cached vector, or `None` when the record is missing, damaged or someone else's.
pub fn cached(path: &Path, key: &Id) -> io::Result<Option<Vec<f32>>> {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut data = Vec::new();
    file.take(RECORD as u64 + 1).read_to_end(&mut data)?;
    if data.len() != RECORD
        || &data[..16] != VERSION
        || &data[16..32] != key
        || sha256(&data[..RECORD - 32]) != data[RECORD - 32..]
    {
        return Ok(None);
    }
    let v = floats(&data[32..RECORD - 32]);
    Ok(((norm32(&v) - 1.0).abs() < 1e-5).then_some(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hash::hex;

    #[test]
    fn the_presets_are_the_authored_ones() {
        // Also catches a checkout that rewrote line endings inside the binary file.
        assert_eq!(
            hex(&sha256(include_bytes!("presets.f32"))),
            "5a219d854e5ca742ea4b5cec6edd4eaa58d940ef3a18d0f8d1c7192d6190e0f6"
        );
        assert_eq!(presets().len(), 6);
    }

    #[test]
    fn rounding_is_half_to_even_and_bad_input_is_refused() {
        // 0.5 and 1.5 quanta of the vector: unit length is not needed, only the ratios to the peak.
        let mut v = vec![0.0f32; DIM];
        (v[0], v[1], v[2]) = (127.0, 0.5, 1.5);
        let row = compact(&v, &presets()).unwrap();
        assert_eq!(&row[12..15], &[127, 0, 2]);
        assert!(compact(&[0.0; DIM], &presets()).is_err());
        v[0] = f32::NAN;
        assert!(compact(&v, &presets()).is_err());
        // Nothing in the leading 128 components.
        let mut tail = vec![0.0f32; DIM];
        tail[200] = 1.0;
        assert!(compact(&tail, &presets()).is_err());
    }

    #[test]
    fn a_damaged_or_foreign_record_is_not_used() {
        let dir = crate::tmpdir("record");
        let path = dir.join("a.vec");
        let mut v = vec![0.0f32; DIM];
        v[0] = 1.0;
        let good = record(&[1; 16], &v);
        assert_eq!(good.len(), 2112);
        std::fs::write(&path, &good).unwrap();
        assert_eq!(cached(&path, &[1; 16]).unwrap(), Some(v.clone()));
        assert_eq!(cached(&path, &[2; 16]).unwrap(), None);
        assert_eq!(cached(&dir.join("none.vec"), &[1; 16]).unwrap(), None);
        // One flipped bit that still leaves a unit vector: only the hash can see it.
        let mut flipped = good.clone();
        flipped[35] ^= 0x80;
        for bad in [flipped, good[..2111].to_vec(), [&good[..], &[0]].concat()] {
            std::fs::write(&path, bad).unwrap();
            assert_eq!(cached(&path, &[1; 16]).unwrap(), None);
        }
        v[0] = 2.0;
        std::fs::write(&path, record(&[1; 16], &v)).unwrap();
        assert_eq!(cached(&path, &[1; 16]).unwrap(), None, "not unit length");
        assert!(verified_model(&path).unwrap_err().contains("does not match the VE12P001 revision"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_parser_refuses_anything_but_a_well_formed_index() {
        let mut row = [0; ROW - 16];
        row[12] = 127;
        let good = write(&BTreeMap::from([([1; 16], row), ([2; 16], row)]));
        assert_eq!(parse(&good).unwrap().len(), 2);
        let reseal = |mut raw: Vec<u8>| {
            let check = adler32(&raw[24..]).to_le_bytes();
            raw[20..24].copy_from_slice(&check);
            raw
        };
        let changed = |at: usize, bytes: &[u8]| {
            let mut raw = good.clone();
            raw[at..at + bytes.len()].copy_from_slice(bytes);
            raw
        };
        for bad in [
            good[..23].to_vec(),
            good[..good.len() - 1].to_vec(),
            changed(8, b"X"),
            changed(16, &[0]),
            changed(good.len() - 1, &[9]),
            reseal(changed(24, &[2; 16])),        // out of order
            reseal(changed(24, &[0; 16])),        // zero key
            reseal(changed(24 + 16, &[0, 0x80])), // score -32768
            reseal(changed(24 + 28, &[126])),     // no component at the peak
            reseal(changed(24 + 29, &[0x80])),    // -128
        ] {
            assert!(parse(&bad).is_err());
        }
    }
}
