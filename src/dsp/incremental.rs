//! An in-memory preview bound to a single immutable decoded source.
use super::{check_audio, validate_brushes, SpectralBrush, Synthesis, HALF, HOP, N};
use rustfft::num_complex::Complex64;
use std::{mem::size_of, ops::Range};

pub const MAX_TRANSFORM_CACHE_BYTES: usize = 32 * 1024 * 1024;

pub struct Preview<'a> {
    pub samples: &'a [Vec<f32>],
    pub recomputed_frames: usize,
}

pub struct IncrementalRender {
    samples: Vec<Vec<f32>>,
    rate: u32,
    synthesis: Synthesis,
    transforms: Vec<Complex64>,
    previous: Vec<SpectralBrush>,
    output: Option<Vec<Vec<f32>>>,
}

impl IncrementalRender {
    /// Own the decoded PCM so cached windows cannot outlive their source.
    /// Cache full complex windows only when the entire cache fits. Both
    /// conjugate bins retain the exact values returned by the forward FFT.
    pub fn new(samples: Vec<Vec<f32>>, rate: u32, transform_budget: usize) -> Result<Self, String> {
        let frames = check_audio(&samples, rate)?;
        let mut synthesis = Synthesis::new();
        let mut transforms = Vec::new();
        let limit = transform_budget.min(MAX_TRANSFORM_CACHE_BYTES) / size_of::<Complex64>();
        let windows = (frames + N - 1) / HOP;
        if let Some(bins) = windows
            .checked_mul(samples.len() * N)
            .filter(|&bins| bins <= limit)
        {
            if transforms.try_reserve_exact(bins).is_ok() {
                for end in (HOP..frames + N).step_by(HOP) {
                    for channel in &samples {
                        synthesis.analysis.analyze(channel, end);
                        transforms.extend_from_slice(&synthesis.analysis.bins);
                    }
                }
            }
        }
        Ok(Self {
            samples,
            rate,
            synthesis,
            transforms,
            previous: Vec::new(),
            output: None,
        })
    }

    pub fn cached_transform_bytes(&self) -> usize {
        self.transforms.capacity() * size_of::<Complex64>()
    }

    /// A failed render leaves the prior recipe and samples available. Empty
    /// recipes use the direct PCM bypass, so crossing that boundary always
    /// updates the whole clip.
    pub fn render(&mut self, brushes: &[SpectralBrush]) -> Result<Preview<'_>, String> {
        let frames = self.samples[0].len();
        validate_brushes(brushes, self.rate, frames)?;
        let mut recomputed_frames = 0;
        if self.output.is_none() || brushes != self.previous {
            let span = if self.output.is_none() || self.previous.is_empty() || brushes.is_empty() {
                0..frames
            } else {
                affected_span(&self.previous, brushes, self.rate, frames)
            };
            recomputed_frames = span.len();
            let rendered = if brushes.is_empty() {
                self.samples.clone()
            } else {
                self.synthesis.render(
                    &self.samples,
                    self.rate,
                    brushes,
                    span.clone(),
                    &self.transforms,
                )?
            };
            if span.len() == frames {
                self.output = Some(rendered);
            } else if let Some(output) = &mut self.output {
                for (channel, patch) in output.iter_mut().zip(rendered) {
                    channel[span.clone()].copy_from_slice(&patch);
                }
            }
            self.previous.clear();
            self.previous.extend_from_slice(brushes);
        }
        Ok(Preview {
            samples: self
                .output
                .as_deref()
                .expect("render initializes its output"),
            recomputed_frames,
        })
    }
}

fn affected_span(
    previous: &[SpectralBrush],
    current: &[SpectralBrush],
    rate: u32,
    frames: usize,
) -> Range<usize> {
    let prefix = previous
        .iter()
        .zip(current)
        .take_while(|(left, right)| left == right)
        .count();
    let previous = &previous[prefix..];
    let current = &current[prefix..];
    let suffix = previous
        .iter()
        .rev()
        .zip(current.iter().rev())
        .take_while(|(left, right)| left == right)
        .count();
    let removed = &previous[..previous.len() - suffix];
    let added = &current[..current.len() - suffix];
    let changed = removed.iter().chain(added);
    let start = changed
        .clone()
        .map(|brush| brush.t0)
        .fold(f64::INFINITY, f64::min);
    let stop = changed.map(|brush| brush.t1).fold(0.0, f64::max);
    // A brush can influence a window center up to one hop beyond its edge.
    // Window synthesis reaches half a window further. Round outwards in the
    // source clock and add a sample of padding for floating-point roundoff.
    let halo = HOP + HALF + 1;
    ((start * rate as f64).floor() as usize).saturating_sub(halo)
        ..((stop * rate as f64).ceil() as usize)
            .saturating_add(halo)
            .min(frames)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::apply;

    const RATE: u32 = 24_000;

    fn brush(start: usize, stop: usize, low_hz: f64, high_hz: f64, gain_db: f64) -> SpectralBrush {
        SpectralBrush {
            t0: start as f64 / RATE as f64,
            t1: stop as f64 / RATE as f64,
            low_hz,
            high_hz,
            gain_db,
        }
    }

    fn fixture(frames: usize, channels: usize) -> Vec<Vec<f32>> {
        (0..channels)
            .map(|ch| {
                (0..frames)
                    .map(|i| ((i * (89 + ch) % 1237) as f32 - 618.0) / 618.0)
                    .collect()
            })
            .collect()
    }

    #[test]
    fn incremental_patches_are_exact_across_boundaries_and_divergence() {
        let frames = 17 * N + 13;
        let source = fixture(frames, 2);
        let first = brush(0, 811, 0.0, 670.0, -30.0);
        let mid = brush(8 * N + 13, 8 * N + 142, 870.0, 887.0, -17.0);
        let end = brush(frames - 768, frames, 3900.0, 12000.0, 9.0);
        let narrow = brush(frames - 2, frames - 1, 11_999.0, 12000.0, -60.0);
        let moved = brush(9 * N + 13, 9 * N + 142, 871.0, 889.0, 10.0);
        let edits = [
            vec![],
            vec![first.clone(), mid.clone(), end.clone()],
            vec![first.clone(), moved.clone(), end.clone()],
            vec![mid.clone(), moved.clone(), end.clone()],
            vec![mid.clone(), moved.clone(), narrow.clone(), end.clone()],
            vec![mid.clone(), moved.clone(), narrow.clone(), end.clone()],
            vec![mid.clone(), moved, end.clone()],
            vec![first.clone(), mid, end],
            vec![],
            vec![first],
        ];
        for (budget, cached) in [(0, false), (MAX_TRANSFORM_CACHE_BYTES, true)] {
            let mut incremental = IncrementalRender::new(source.clone(), RATE, budget).unwrap();
            assert_eq!(incremental.cached_transform_bytes() > 0, cached);
            for (index, edit) in edits.iter().enumerate() {
                let full = apply(&source, RATE, edit).unwrap();
                let preview = incremental.render(edit).unwrap();
                assert_eq!(preview.samples, full, "index {index}, cached {cached}");
                match index {
                    2 | 3 | 4 | 6 | 7 => assert!((1..frames).contains(&preview.recomputed_frames)),
                    5 => assert_eq!(preview.recomputed_frames, 0),
                    _ => assert_eq!(preview.recomputed_frames, frames),
                }
            }
        }
    }

    #[test]
    fn short_mono_matches_full_render_and_bad_change_leaves_preview_intact() {
        for frames in [1, HOP - 1, HOP, HOP + 1] {
            let source = fixture(frames, 1);
            let baseline = vec![brush(0, frames, 0.0, 12000.0, -20.0)];
            let next = vec![brush(0, frames, 0.0, 12000.0, 11.0)];
            let invalid = vec![brush(0, frames, 0.0, 12000.0, f64::NAN)];
            let mut incremental = IncrementalRender::new(source.clone(), RATE, 1).unwrap();
            assert_eq!(incremental.cached_transform_bytes(), 0);
            let old = incremental.render(&baseline).unwrap().samples.to_vec();
            assert!(incremental.render(&invalid).is_err());
            let recovered = incremental.render(&baseline).unwrap();
            assert_eq!(recovered.recomputed_frames, 0);
            assert_eq!(recovered.samples, old);
            assert_eq!(
                incremental.render(&next).unwrap().samples,
                apply(&source, RATE, &next).unwrap()
            );
        }
    }

    #[test]
    fn transform_budget_is_capped() {
        let source = fixture(96_000 * 6, 2);
        let incremental = IncrementalRender::new(source, 96_000, usize::MAX).unwrap();
        assert_eq!(incremental.cached_transform_bytes(), 0);
    }
}
