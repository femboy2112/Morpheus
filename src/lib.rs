//! Morpheus v1. A recipe is replayed against the original PCM, never an image.
pub mod dsp;
pub mod variation;
pub mod wav;

use dsp::SpectralBrush;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wav::Clip;

pub const WIDTH: usize = 960;
pub const HEIGHT: usize = 384;
pub const MAX_BRUSHES: usize = 128;
pub const MAX_RECIPE_BYTES: usize = 64 * 1024;

pub fn digest(input: &[u8]) -> String {
    format!("{:x}", Sha256::digest(input))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub version: u32,
    pub brushes: Vec<SpectralBrush>,
}

impl Recipe {
    pub fn read(bytes: &[u8], source: &Clip) -> Result<Self, String> {
        if bytes.len() > MAX_RECIPE_BYTES {
            return Err("Recipe exceeds 64 KiB".into());
        }
        let recipe: Self =
            serde_json::from_slice(bytes).map_err(|e| format!("Invalid recipe: {e}"))?;
        // Serde structs can also deserialize positional sequences. The on-disk
        // format deliberately requires named keys, including on every brush.
        let object: serde_json::Value = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        if !object
            .get("brushes")
            .and_then(|b| b.as_array())
            .is_some_and(|a| a.iter().all(|b| b.is_object()))
        {
            return Err("Use a recipe object with named fields for each brush".into());
        }
        recipe.validate(source)?;
        Ok(recipe)
    }
    pub fn validate(&self, source: &Clip) -> Result<(), String> {
        if self.version != 1 || self.brushes.len() > MAX_BRUSHES {
            return Err("Expected recipe version 1 with at most 128 brushes".into());
        }
        let frames = source.planes.first().ok_or("Empty clip")?.len();
        for (i, b) in self.brushes.iter().enumerate() {
            dsp::validate(b, source.rate, frames).map_err(|e| format!("Brush {}: {e}", i + 1))?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Report {
    pub engine: &'static str,
    pub sample_rate: u32,
    pub channels: usize,
    pub frames: usize,
    pub peak: f64,
    pub clipped_samples: usize,
    pub source_sha256: String,
    pub recipe_sha256: String,
    pub output_sha256: String,
}

pub struct Render {
    pub wav: Vec<u8>,
    pub report: Report,
}

/// Hash the literal files. A digest is a reproducibility aid, not a signature.
pub fn render(source_bytes: &[u8], recipe_bytes: &[u8]) -> Result<Render, String> {
    let source = wav::decode(source_bytes)?;
    let recipe = Recipe::read(recipe_bytes, &source)?;
    let rendered = Clip {
        rate: source.rate,
        planes: dsp::apply(&source.planes, source.rate, &recipe.brushes)?,
    };
    let output = wav::encode(&rendered)?;
    let report = Report {
        engine: env!("CARGO_PKG_VERSION"),
        sample_rate: source.rate,
        channels: source.planes.len(),
        frames: source.planes[0].len(),
        peak: f64::from(output.peak),
        clipped_samples: output.clipped_samples,
        source_sha256: digest(source_bytes),
        recipe_sha256: digest(recipe_bytes),
        output_sha256: digest(&output.bytes),
    };
    Ok(Render {
        wav: output.bytes,
        report,
    })
}

pub fn analyze(input: &[u8]) -> Result<Vec<u8>, String> {
    let clip = wav::decode(input)?;
    let mut pgm = format!("P5\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    pgm.extend(dsp::spectrum(&clip.planes, clip.rate, WIDTH, HEIGHT)?);
    Ok(pgm)
}

/// A synthetic calibration signal. Crossing chirps and transient noise reveal
/// frequency selectivity, channel independence, and both time boundaries.
pub fn fixture() -> Result<Vec<u8>, String> {
    use std::f64::consts::{PI, TAU};
    let rate = 24_000;
    let mut clip = Clip {
        rate,
        planes: vec![Vec::new(), Vec::new()],
    };
    let mut state = 45219u32;
    for i in 0..4 * rate {
        let t = i as f64 / rate as f64;
        let fade = (t.min(4. - t) / 0.04).min(1.);
        let burst = [0.32, 1.23, 2.89, 3.48]
            .iter()
            .map(|start| {
                let x = t - start;
                if x >= 0. {
                    (-22. * x).exp()
                } else {
                    0.
                }
            })
            .sum::<f64>();
        let up = (TAU * (240. * t + 1130. * t * t)).sin();
        let down = (TAU * (9900. * t - 1190. * t * t)).sin();
        let mut ripple = 0.;
        for k in 1..=7 {
            let f = k as f64;
            ripple += (TAU * (1230. * t - 220. * t * t) * f + 95. * f * (PI * t).cos()).sin() / f;
        }
        for (ch, samples) in clip.planes.iter_mut().enumerate() {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = state as i32 as f64 / 2147483648.;
            let sweep = if ch == 0 { up } else { down };
            samples.push(
                (fade * (0.085 * sweep + 0.042 * ripple + noise * (0.001 + 0.23 * burst))) as f32,
            );
        }
    }
    Ok(wav::encode(&clip)?.bytes)
}
