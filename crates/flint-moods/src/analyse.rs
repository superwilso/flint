//! Decode, window, run the model and publish the index. Finished vectors are cached one file at a
//! time, so a failed or cancelled run resumes, and the previous index stays until a run is whole.

use crate::index::{self, Compact, Id, DIM};
use crate::{cancelled, shown};
use flint_core::{cache, engine};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Mutex};
use std::time::Instant;

/// One window of mono 32 kHz audio in, one embedding of [`DIM`] values out.
pub type Model<'a> = dyn Fn(&[f32]) -> Result<Vec<f32>, String> + Sync + 'a;

/// Ten seconds at 32 kHz; a final fragment under two seconds is discarded.
const WINDOW: usize = 320_000;
const SHORTEST: usize = 64_000;

pub struct Options<'a> {
    /// The moods cache folder; records go in its revision subfolder.
    pub cache: &'a Path,
    pub out: &'a Path,
    pub jobs: usize,
    pub rebuild: bool,
    pub stop: Option<&'a Path>,
}

/// Analyse `files` (content key, path) and replace `out` with their index.
pub fn analyse(options: &Options, files: &[(String, PathBuf)], model: &Model<'_>) -> Result<(), String> {
    let ffmpeg = std::sync::OnceLock::new();
    // Looked for once, before the first song, and only when something needs decoding.
    let ready = || ffmpeg.set(engine::locate_ffmpeg()?).map_err(|_| "FFmpeg was looked for twice".into());
    run(options, files, &ready, &|path| encode(ffmpeg.get().expect("ready ran"), model, path))
}

/// The embedding of one file, or `None` when it is too short to judge.
type Encode<'a> = dyn Fn(&Path) -> Result<Option<Vec<f32>>, String> + Sync + 'a;

fn run(
    o: &Options,
    files: &[(String, PathBuf)],
    ready: &dyn Fn() -> Result<(), String>,
    encode: &Encode<'_>,
) -> Result<(), String> {
    if o.out.extension().is_none_or(|e| e != "mood") || o.out.is_symlink() {
        return Err("choose a .mood output file".into());
    }
    if o.out.exists() {
        let mut head = Vec::new();
        fs::File::open(o.out).and_then(|f| f.take(8).read_to_end(&mut head)).map_err(shown(o.out))?;
        if head != index::VERSION[..8] {
            return Err("refusing to replace an unrelated file".into());
        }
    }
    if !(1..=8).contains(&o.jobs) {
        return Err("choose 1 to 8 jobs".into());
    }
    if !(1..=index::MAX_ROWS).contains(&files.len()) {
        return Err("invalid index size".into());
    }
    let start = Instant::now();
    let directory = o.cache.join(index::REVISION);
    let presets = index::presets();
    let mut rows = BTreeMap::<Id, Compact>::new();
    let mut todo = VecDeque::new();
    let mut seen = HashSet::new();
    for (content, path) in files {
        let key = index::recording_id(content);
        if !seen.insert(key) || key == [0; 16] {
            return Err("duplicate or empty recording identifier".into());
        }
        let blob = directory.join(format!("{}.vec", crate::hash::hex(&key)));
        let vector = if o.rebuild { None } else { index::cached(&blob, &key).map_err(shown(&blob))? };
        match vector {
            Some(v) => {
                rows.insert(key, index::compact(&v, &presets)?);
            }
            None => todo.push_back((key, path, blob, stamp(path).map_err(shown(path))?)),
        }
    }
    let (hits, new) = (rows.len(), todo.len());
    println!("{hits} cached, {new} to analyse");
    if new > 0 {
        ready()?;
    }

    let job = |(key, path, blob, before): (Id, &PathBuf, PathBuf, _)| -> Result<Option<(Id, Compact)>, String> {
        cancelled(o.stop)?;
        let Some(vector) = encode(path)? else { return Ok(None) };
        if stamp(path).map_err(shown(path))? != before {
            return Err("audio changed during analysis".into());
        }
        let row = index::compact(&vector, &presets)?;
        write(&blob, &index::record(&key, &vector)).map_err(shown(&blob))?;
        Ok(Some((key, row)))
    };
    let queue = Mutex::new(todo);
    let (mut failures, mut skipped) = (0, 0);
    std::thread::scope(|scope| {
        // The receiver lives inside the scope: once it goes, no worker starts another file.
        let (send, receive) = mpsc::channel();
        for _ in 0..o.jobs.min(new) {
            let (send, queue, job) = (send.clone(), &queue, &job);
            scope.spawn(move || loop {
                let Some(item) = queue.lock().expect("queue").pop_front() else { break };
                let path = item.1;
                if send.send((path, job(item))).is_err() {
                    break;
                }
            });
        }
        drop(send);
        for (path, result) in receive {
            cancelled(o.stop)?;
            match result {
                Ok(Some((key, row))) => {
                    rows.insert(key, row);
                }
                Ok(None) => {
                    skipped += 1;
                    println!("{}: skipped, under two seconds", path.display());
                }
                Err(e) => {
                    failures += 1;
                    eprintln!("{}: {e}", path.display());
                }
            }
            let done = rows.len() + failures + skipped;
            if done.is_multiple_of(24) {
                println!("{done}/{} processed", files.len());
            }
        }
        Ok::<_, String>(())
    })?;
    if failures > 0 {
        return Err(format!("{failures} failed, previous index preserved"));
    }
    if rows.is_empty() {
        return Err("every song is under two seconds, previous index preserved".into());
    }
    let data = index::write(&rows);
    cancelled(o.stop)?;
    write(o.out, &data).map_err(shown(o.out))?;
    let seconds = start.elapsed().as_secs_f64();
    let tracks = flint_core::plural(rows.len());
    println!("{} track{tracks}, {hits} cached, 0 failed, {} bytes, {seconds:.2}s", rows.len(), data.len());
    if new > 0 {
        println!("{:.2} new recordings/s", new as f64 / seconds.max(0.001));
    }
    Ok(())
}

/// What must not change while a file is being analysed.
fn stamp(path: &Path) -> io::Result<(u64, std::time::SystemTime)> {
    let m = fs::metadata(path)?;
    Ok((m.len(), m.modified()?))
}

fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    cache::write_atomic(path, data)
}

/// The first ten minutes of one recording, through the model.
fn encode(ffmpeg: &Path, model: &Model<'_>, path: &Path) -> Result<Option<Vec<f32>>, String> {
    let path = std::path::absolute(path).map_err(shown(path))?;
    // FFmpeg's messages go straight to our stderr, so no pipe of them can fill and hang it.
    let mut child = engine::quiet(&mut Command::new(ffmpeg))
        .args(["-nostdin", "-loglevel", "error", "-threads", "1", "-protocol_whitelist", "file", "-i"])
        .arg(path)
        .args(["-vn", "-t", "600", "-ac", "1", "-ar", "32000", "-f", "f32le", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start FFmpeg: {e}"))?;
    let result = windows(child.stdout.take().expect("piped"), model);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let vector = result?;
    if !status.success() {
        return Err("FFmpeg could not decode it".into());
    }
    Ok(vector)
}

/// The normalised mean of the model's answers, or `None` when there was not one window.
fn windows(mut pcm: impl Read, model: &Model<'_>) -> Result<Option<Vec<f32>>, String> {
    let mut sum = Vec::<f32>::new();
    let mut count = 0;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        pcm.by_ref().take(WINDOW as u64 * 4).read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() / 4 < SHORTEST {
            break;
        }
        let out = model(&index::floats(&bytes))?;
        if out.len() != DIM {
            return Err("invalid model output".into());
        }
        if count == 0 {
            sum = out;
        } else {
            sum.iter_mut().zip(out).for_each(|(sum, x)| *sum += x);
        }
        count += 1;
    }
    if count == 0 {
        return Ok(None);
    }
    sum.iter_mut().for_each(|x| *x /= count as f32);
    let norm = index::norm32(&sum);
    if !norm.is_finite() || norm == 0.0 {
        return Err("invalid model output".into());
    }
    sum.iter_mut().for_each(|x| *x /= norm);
    Ok(Some(sum))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(n: usize) -> Vec<f32> {
        let mut v = vec![0.0; DIM];
        v[n] = 1.0;
        v
    }

    fn setup(name: &str) -> (PathBuf, Vec<(String, PathBuf)>) {
        let root = crate::tmpdir(name);
        let files = [2u8, 1]
            .map(|n| {
                let path = root.join(format!("{n}.flac"));
                fs::write(&path, [n]).unwrap();
                (format!("key-{n}"), path)
            })
            .to_vec();
        (root, files)
    }

    fn options<'a>(root: &'a Path, out: &'a Path, stop: Option<&'a Path>) -> Options<'a> {
        Options { cache: root, out, jobs: 1, rebuild: false, stop }
    }

    fn vecs(root: &Path) -> Vec<PathBuf> {
        let mut found: Vec<_> = fs::read_dir(root.join(index::REVISION))
            .map(|d| d.flatten().map(|e| e.path()).collect())
            .unwrap_or_default();
        found.sort();
        found
    }

    fn stem(path: &Path) -> usize {
        path.file_stem().unwrap().to_str().unwrap().parse().unwrap()
    }

    #[test]
    fn sort_cache_damage_and_removed_song() {
        let (root, mut files) = setup("cache");
        let out = root.join("mix.mood");
        let calls = Mutex::new(0);
        let encode = |path: &Path| {
            *calls.lock().unwrap() += 1;
            Ok(Some(unit(stem(path))))
        };
        let go = |files: &[(String, PathBuf)], rebuild| {
            run(&Options { rebuild, ..options(&root, &out, None) }, files, &|| Ok(()), &encode).unwrap();
            fs::read(&out).unwrap()
        };
        let first = go(&files, false);
        assert_eq!(first.len(), 24 + 2 * 156);
        assert_eq!(first[24..40], index::recording_id("key-1").min(index::recording_id("key-2")));
        files.reverse();
        assert_eq!(go(&files, false), first);
        assert_eq!(*calls.lock().unwrap(), 2);
        let blobs = vecs(&root);
        fs::copy(&blobs[1], &blobs[0]).unwrap();
        assert_eq!(go(&files, false), first);
        assert_eq!(*calls.lock().unwrap(), 3);
        fs::write(&blobs[1], b"cut short").unwrap();
        assert_eq!(go(&files, false), first);
        assert_eq!(*calls.lock().unwrap(), 4);
        files.pop();
        assert_eq!(go(&files, false).len(), 24 + 156);
        go(&files, true);
        assert_eq!(*calls.lock().unwrap(), 5);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_cancelled_run_keeps_finished_vectors_and_the_old_index() {
        let (root, files) = setup("cancel");
        let (out, stop) = (root.join("mix.mood"), root.join("stop"));
        fs::write(&out, b"CMOOD001old").unwrap();
        // Stop is pressed while the second file is being analysed.
        let err = run(&options(&root, &out, Some(&stop)), &files, &|| Ok(()), &|path| {
            if stem(path) == 1 {
                fs::write(&stop, []).unwrap();
                return Err("interrupted".into());
            }
            Ok(Some(unit(0)))
        });
        assert_eq!(err.unwrap_err(), "Cancelled");
        assert_eq!(fs::read(&out).unwrap(), b"CMOOD001old");
        assert_eq!(vecs(&root).len(), 1);
        // Stop pressed as the last file finishes: nothing is published.
        let err = run(&options(&root, &out, Some(&stop)), &files[..1], &|| Ok(()), &|_| unreachable!("cached"));
        assert_eq!(err.unwrap_err(), "Cancelled");
        assert_eq!(fs::read(&out).unwrap(), b"CMOOD001old");
        // Already stopped: no further file is started.
        let err = run(&options(&root, &out, Some(&stop)), &files, &|| Ok(()), &|_| unreachable!("started after stop"));
        assert_eq!(err.unwrap_err(), "Cancelled");
        fs::remove_file(&stop).unwrap();
        let again = Mutex::new(Vec::new());
        run(&options(&root, &out, Some(&stop)), &files, &|| Ok(()), &|path| {
            again.lock().unwrap().push(stem(path));
            Ok(Some(unit(1)))
        })
        .unwrap();
        assert_eq!(fs::read(&out).unwrap().len(), 336);
        assert_eq!(*again.lock().unwrap(), [1]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn refusals_leave_nothing_behind() {
        let (root, files) = setup("refuse");
        let out = root.join("mix.mood");
        let changed = run(&options(&root, &out, None), &files, &|| Ok(()), &|path| {
            fs::write(path, b"new media").unwrap();
            Ok(Some(unit(0)))
        });
        assert_eq!(changed.unwrap_err(), "2 failed, previous index preserved");
        assert!(!out.exists() && vecs(&root).is_empty());
        let never = |_: &Path| -> Result<Option<Vec<f32>>, String> { unreachable!("refused before analysis") };
        let refused = |o: Options, files: &[(String, PathBuf)]| run(&o, files, &|| Ok(()), &never).unwrap_err();
        let text = root.join("notes.txt");
        assert_eq!(refused(options(&root, &text, None), &files), "choose a .mood output file");
        fs::write(&out, b"someone else's").unwrap();
        assert_eq!(refused(options(&root, &out, None), &files), "refusing to replace an unrelated file");
        fs::remove_file(&out).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&text, &out).unwrap();
            assert_eq!(refused(options(&root, &out, None), &files), "choose a .mood output file");
            fs::remove_file(&out).unwrap();
        }
        let jobs = Options { jobs: 9, ..options(&root, &out, None) };
        assert_eq!(refused(jobs, &files), "choose 1 to 8 jobs");
        assert_eq!(refused(options(&root, &out, None), &[]), "invalid index size");
        let twice = [files[0].clone(), files[0].clone()];
        assert_eq!(refused(options(&root, &out, None), &twice), "duplicate or empty recording identifier");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_very_short_song_is_left_out_and_the_rest_is_published() {
        let (root, files) = setup("short");
        let out = root.join("mix.mood");
        let go = |shortest| {
            run(&options(&root, &out, None), &files, &|| Ok(()), &|path| {
                Ok((stem(path) > shortest).then(|| unit(stem(path))))
            })
        };
        assert!(go(9).unwrap_err().starts_with("every song is under two seconds"));
        assert!(!out.exists());
        go(1).unwrap();
        assert_eq!(fs::read(&out).unwrap().len(), 24 + 156, "one of two");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn no_ffmpeg_is_said_once_and_only_when_it_is_needed() {
        let (root, files) = setup("noffmpeg");
        let out = root.join("mix.mood");
        let none = || Err("FFmpeg was not found".to_string());
        let why = run(&options(&root, &out, None), &files, &none, &|_| unreachable!("no song is tried"));
        assert_eq!(why.unwrap_err(), "FFmpeg was not found");
        run(&options(&root, &out, None), &files, &|| Ok(()), &|_| Ok(Some(unit(0)))).unwrap();
        run(&options(&root, &out, None), &files, &none, &|_| unreachable!("cached")).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn windows_are_ten_seconds_and_a_short_tail_is_dropped() {
        let seen = Mutex::new(Vec::new());
        let model = |x: &[f32]| {
            seen.lock().unwrap().push(x.len());
            Ok(unit(seen.lock().unwrap().len() - 1))
        };
        let pcm = |samples: usize| io::repeat(0).take(samples as u64 * 4);
        assert_eq!(windows(pcm(SHORTEST - 1), &model).unwrap(), None);
        let two = windows(pcm(WINDOW + SHORTEST), &model).unwrap().unwrap();
        assert_eq!(*seen.lock().unwrap(), [WINDOW, SHORTEST]);
        assert_eq!(two[0], two[1]);
        assert!((index::norm32(&two) - 1.0).abs() < 1e-6);
        seen.lock().unwrap().clear();
        windows(pcm(WINDOW + SHORTEST - 1), &model).unwrap();
        assert_eq!(*seen.lock().unwrap(), [WINDOW]);
        assert!(windows(pcm(WINDOW), &|_| Ok(vec![0.0; DIM])).is_err());
        assert!(windows(pcm(WINDOW), &|_| Ok(vec![1.0; 3])).is_err());
    }

    /// The real decoder, on a WAV made here. Skipped, saying so, without FFmpeg.
    #[test]
    fn ffmpeg_decodes_and_a_failing_model_does_not_leave_it_running() {
        let Ok(ffmpeg) = engine::locate_ffmpeg() else {
            eprintln!("skipped: no FFmpeg");
            return;
        };
        let root = crate::tmpdir("ffmpeg");
        let path = root.join("a.wav");
        let data = vec![0u8; 32_000 * 2 * 25];
        let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\0\x7d\0\0\0\xfa\0\0\x02\0\x10\0data".to_vec();
        wav.extend((data.len() as u32).to_le_bytes());
        wav.extend(data);
        fs::write(&path, wav).unwrap();
        let seen = Mutex::new(Vec::new());
        let model = |x: &[f32]| {
            seen.lock().unwrap().push(x.len());
            Ok(unit(0))
        };
        assert_eq!(encode(&ffmpeg, &model, &path).unwrap(), Some(unit(0)));
        assert_eq!(*seen.lock().unwrap(), [WINDOW, WINDOW, 160_000]);
        assert_eq!(encode(&ffmpeg, &|_| Err("model".into()), &path).unwrap_err(), "model");
        fs::write(&path, b"not audio").unwrap();
        assert!(encode(&ffmpeg, &model, &path).unwrap_err().starts_with("FFmpeg could not"));
        fs::remove_dir_all(root).unwrap();
    }
}
