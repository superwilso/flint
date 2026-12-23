//! The one door to a model: everything else takes it as a plain function.

use crate::analyse::Model;
use crate::{index, setup};
use rten::{RunOptions, ThreadPool};
use rten_tensor::prelude::*;
use rten_tensor::{NdTensorView, Tensor};
use std::path::Path;
use std::sync::Arc;

/// The model in `home` (the moods folder, where Set up put what it downloaded), or the one at
/// `model`, ready to run.
pub fn load(home: &Path, model: Option<&Path>) -> Result<Box<Model<'static>>, String> {
    let path = match model {
        Some(path) => path.to_owned(),
        None => home.join(setup::MODEL_NAME),
    };
    if model.is_none() && !path.is_file() {
        return Err("Set up Moods first: press Set up on the Moods page, or run `flint moods setup`.".into());
    }
    let bytes = index::verified_model(&path).map_err(|e| {
        // Set up's own file, readable but wrong: with it gone, Set up is offered again.
        if model.is_none() && std::fs::File::open(&path).is_ok() && std::fs::remove_file(&path).is_ok() {
            return format!("{e}, so it was removed. Set up Moods again.");
        }
        e
    })?;
    // ponytail: about a third of rten's time here is ReduceMax over an axis of size 1 (rten
    // src/ops/reduce.rs). Worth a newer rten if that gets fixed upstream.
    let model = rten::Model::load(bytes).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Box::new(move |window: &[f32]| run(&model, window)))
}

fn run(model: &rten::Model, window: &[f32]) -> Result<Vec<f32>, String> {
    // One thread for each of analyse's workers, each its own: a shared pool of one would make
    // them take turns.
    thread_local! {
        static ONE: Arc<ThreadPool> = Arc::new(ThreadPool::with_num_threads(1));
    }
    let mut options = RunOptions::default();
    options.thread_pool = Some(ONE.with(Arc::clone));
    let input = NdTensorView::from_data([1, window.len()], window);
    let output = model.run_one(input.into(), Some(options)).map_err(|e| format!("the model failed: {e}"))?;
    let output: Tensor<f32> = output.try_into().map_err(|_| "invalid model output")?;
    Ok(output.slice(0).to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made-up audio, the same in the script that saved Python's vectors: noise and a sawtooth.
    fn window(seed: u32, samples: u32) -> Vec<f32> {
        let mut x = seed;
        let period = 20 + seed * 37;
        (0..samples)
            .map(|i| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (f64::from(x >> 16) - 32768.0) / 32768.0;
                let tone = f64::from(i % period) / f64::from(period) - 0.5;
                (noise * 0.05 * f64::from(seed) + tone * 0.5) as f32
            })
            .collect()
    }

    /// The real model against ONNX Runtime's answers (Python, one thread), saved in `tests-data`.
    /// Needs `FLINT_MOOD_MODEL`, the downloaded model; CI sets it.
    #[test]
    fn the_engine_agrees_with_python() {
        let Some(path) = std::env::var_os("FLINT_MOOD_MODEL") else {
            eprintln!("skipped: set FLINT_MOOD_MODEL to mn20.onnx");
            return;
        };
        let model = load(Path::new("."), Some(Path::new(&path))).unwrap();
        let python = index::floats(include_bytes!("../tests-data/model_windows.f32"));
        for ((seed, samples), want) in [(1, 64_000), (2, 100_003), (3, 320_000)].into_iter().zip(python.chunks(512)) {
            let got = model(&window(seed, samples)).unwrap();
            assert_eq!(got.len(), index::DIM);
            let dot: f32 = got.iter().zip(want).map(|(a, b)| a * b).sum();
            let cosine = dot / (index::norm32(&got) * index::norm32(want));
            assert!(cosine > 0.999, "window {seed}: cosine {cosine}");
        }
    }

    #[test]
    fn a_missing_or_wrong_model_is_said_before_anything_runs() {
        let home = crate::tmpdir("engine");
        let why = |model| load(&home, model).err().expect("no model here");
        assert!(why(None).starts_with("Set up Moods first"), "{}", why(None));
        std::fs::write(home.join(setup::MODEL_NAME), b"another model").unwrap();
        let damaged = why(None);
        assert!(damaged.contains("does not match") && damaged.ends_with("Set up Moods again."), "{damaged}");
        assert!(setup::needed(&home) && why(None).starts_with("Set up Moods first"), "Set up is offered again");
        let own = home.join("own.onnx");
        std::fs::write(&own, b"theirs").unwrap();
        assert!(why(Some(&own)).contains("does not match") && own.exists(), "their file stays");
        assert!(why(Some(&home.join("nothing.onnx"))).contains("nothing.onnx"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
