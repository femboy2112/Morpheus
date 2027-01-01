//! Measure repeated edits and compare every sample bit with a full render.
use morpheus::{
    digest,
    dsp::{self, IncrementalRender, SpectralBrush, MAX_TRANSFORM_CACHE_BYTES},
    fixture, wav, Recipe,
};
use serde_json::{json, Value};
use std::time::Instant;

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

fn measure(clip: wav::Clip) -> Result<Value, String> {
    let frames = clip.planes[0].len();
    let rate = clip.rate;
    let mut recipe = Recipe::read(include_bytes!("cut.json"), &clip)?;
    let source = clip.planes.clone();
    let start = Instant::now();
    let mut incremental = IncrementalRender::new(clip.planes, rate, MAX_TRANSFORM_CACHE_BYTES)?;
    let prepare_ms = ms(start);
    let cached_transform_bytes = incremental.cached_transform_bytes();
    let start = Instant::now();
    incremental.render(&recipe.brushes)?;
    let first_ms = ms(start);

    // The edited region ends one sample from the source boundary.
    let end = (frames - 1) as f64 / rate as f64;
    recipe.brushes.push(SpectralBrush {
        t0: end - 0.04,
        t1: end,
        low_hz: 7000.0,
        high_hz: 8000.0,
        gain_db: -24.0,
    });

    let mut rows = Vec::new();
    let mut output_digest = String::new();
    for index in 0..12 {
        recipe.brushes.last_mut().unwrap().gain_db = if index % 2 == 0 { -24.0 } else { -18.0 };
        let start = Instant::now();
        let full = dsp::apply(&source, rate, &recipe.brushes)?;
        let full_ms = ms(start);
        let start = Instant::now();
        let preview = incremental.render(&recipe.brushes)?;
        let incremental_ms = ms(start);
        assert!(preview
            .samples
            .iter()
            .flatten()
            .zip(full.iter().flatten())
            .all(|(cached, fresh)| cached.to_bits() == fresh.to_bits()));
        output_digest = digest(&wav::encode_planes(rate, preview.samples)?.bytes);
        rows.push(json!({
            "full_ms": full_ms,
            "incremental_ms": incremental_ms,
            "recomputed_frames": preview.recomputed_frames
        }));
    }
    Ok(json!({
        "frames": frames,
        "rate": rate,
        "channels": source.len(),
        "prepare_ms": prepare_ms,
        "first_ms": first_ms,
        "cached_transform_bytes": cached_transform_bytes,
        "final_output_sha256": output_digest,
        "samples_bit_identical": true,
        "repeats": rows,
    }))
}

fn main() -> Result<(), String> {
    let small = wav::decode(&fixture()?)?;
    let large = wav::Clip {
        rate: 96_000,
        planes: small
            .planes
            .iter()
            .map(|channel| channel.repeat(30))
            .collect(),
    };
    let results = [measure(small)?, measure(large)?];
    println!(
        "{}",
        serde_json::to_string_pretty(&results).map_err(|err| err.to_string())?
    );
    Ok(())
}
