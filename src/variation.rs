//! Reproducible candidates, each adding one cut to the parent's recipe.
//! The picked rectangle is serialized so replay never needs to pick it again.
use crate::{
    dsp::{self, SpectralBrush},
    wav::Clip,
    Recipe, HEIGHT, MAX_BRUSHES, WIDTH,
};
use sha2::{Digest, Sha256};

pub fn children(source: &Clip, parent: &Recipe, seed: u64) -> Result<Vec<Recipe>, String> {
    parent.validate(source)?;
    if parent.brushes.len() >= MAX_BRUSHES {
        return Err("No room for another brush in this recipe".into());
    }
    let audio = dsp::apply(&source.planes, source.rate, &parent.brushes)?;
    let image = dsp::spectrum(&audio, source.rate, WIDTH, HEIGHT)?;
    let brightest = *image.iter().max().ok_or("Empty analysis")?;
    if brightest == 0 {
        return Err("No energy above the display floor in the parent".into());
    }
    // Choose among pixels within ~15 dB of the displayed maximum. A high
    // magnitude makes a useful target, but does not guarantee a perceptual change.
    let available: Vec<_> = image
        .iter()
        .enumerate()
        .filter_map(|(i, v)| (v.saturating_add(40) >= brightest).then_some(i))
        .collect();
    let seconds = source.planes[0].len() as f64 / source.rate as f64;
    let limit = source.rate as f64 / 2.;
    let mut result = Vec::new();
    for (i, (time_radius, band_radius)) in [
        (0.055, 1.0),
        (1.0, 0.018),
        (0.12, 0.12),
        (0.27, 0.065),
        (0.09, 0.30),
        (0.45, 0.21),
    ]
    .into_iter()
    .enumerate()
    {
        let hash = Sha256::digest([seed.to_le_bytes(), (i as u64).to_le_bytes()].concat());
        let choice = u32::from_le_bytes([hash[0], hash[1], hash[2], hash[3]]) as usize;
        let pixel = available[choice % available.len()];
        let t = ((pixel % WIDTH) as f64 + 0.5) / WIDTH as f64;
        let f = 1. - ((pixel / WIDTH) as f64 + 0.5) / HEIGHT as f64;
        let mut child = parent.clone();
        child.brushes.push(SpectralBrush {
            t0: (t - time_radius).max(0.) * seconds,
            t1: (t + time_radius).min(1.) * seconds,
            low_hz: (f - band_radius).max(0.) * limit,
            high_hz: (f + band_radius).min(1.) * limit,
            gain_db: -9. - (hash[4] % 29) as f64,
        });
        child.validate(source)?;
        result.push(child);
    }
    Ok(result)
}
