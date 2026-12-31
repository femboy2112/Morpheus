//! A spectrogram is a display, never the source for a render. A brush scales
//! the *complex* coefficients of the original, identically on both channels.
use rustfft::{num_complex::Complex64, Fft, FftPlanner};
use serde::{Deserialize, Serialize};
use std::{f64::consts::TAU, sync::Arc};

const N: usize = 2048;
const HALF: usize = N / 2;
const HOP: usize = N / 4;
const MIN_DB: f64 = -60.0;
const MAX_DB: f64 = 12.0;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SpectralBrush {
    pub t0: f64,
    pub t1: f64,
    pub low_hz: f64,
    pub high_hz: f64,
    pub gain_db: f64,
}

pub fn validate(b: &SpectralBrush, sample_rate: u32, frames: usize) -> Result<(), String> {
    if sample_rate == 0 || frames == 0 {
        return Err("audio must have a positive sample rate and duration".into());
    }
    let duration = frames as f64 / sample_rate as f64;
    // Allow a nanosecond of end-time roundoff after a JSON round trip.
    if !(0.0 <= b.t0 && b.t0 < duration && b.t0 < b.t1 && b.t1 <= duration + 1e-9) {
        return Err(format!(
            "brush times must increase within 0..{duration} seconds"
        ));
    }
    let nyquist = sample_rate as f64 / 2.0;
    if !(0.0 <= b.low_hz && b.low_hz < b.high_hz && b.high_hz <= nyquist) {
        return Err(format!(
            "brush frequencies must increase within 0..{nyquist} Hz"
        ));
    }
    if !(MIN_DB..=MAX_DB).contains(&b.gain_db) {
        return Err(format!("brush gain must be within {MIN_DB}..{MAX_DB} dB"));
    }
    Ok(())
}

fn check_audio(samples: &[Vec<f32>], sample_rate: u32) -> Result<usize, String> {
    if !(1..=2).contains(&samples.len()) || samples[0].is_empty() || sample_rate == 0 {
        return Err("expected nonempty mono or stereo audio and a positive sample rate".into());
    }
    let frames = samples[0].len();
    if samples
        .iter()
        .any(|ch| ch.len() != frames || !ch.iter().all(|x| x.is_finite()))
    {
        return Err("channels must have equal length and finite samples".into());
    }
    Ok(frames)
}

// Frame ends are exclusive. Using ends instead of centers keeps indices
// unsigned, including for windows centered before the first input sample.
struct Analysis {
    window: Vec<f64>,
    bins: Vec<Complex64>,
    fft: Arc<dyn Fft<f64>>,
    scratch: Vec<Complex64>,
}

impl Analysis {
    fn new() -> Self {
        let fft = FftPlanner::new().plan_fft_forward(N);
        Self {
            window: (0..N)
                .map(|j| 0.5 - 0.5 * (TAU * j as f64 / N as f64).cos())
                .collect(),
            bins: vec![Complex64::default(); N],
            scratch: vec![Complex64::default(); fft.get_inplace_scratch_len()],
            fft,
        }
    }

    fn analyze(&mut self, channel: &[f32], end: usize) {
        self.bins.fill(Complex64::default());
        let overlap = &channel[end.saturating_sub(N)..end.min(channel.len())];
        for (offset, &sample) in overlap.iter().enumerate() {
            let j = N.saturating_sub(end) + offset;
            self.bins[j].re = sample as f64 * self.window[j];
        }
        self.fft
            .process_with_scratch(&mut self.bins, &mut self.scratch);
    }
}

// Full weight inside a brush, smoothly fading out over one hop or bin.
// Even a brush narrower than the analysis grid can affect its neighbors.
fn feather(distance: f64) -> f64 {
    let x = (1.0 - distance).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn gains(brushes: &[SpectralBrush], center: usize, sample_rate: u32, out: &mut [f64; HALF + 1]) {
    // Accumulate dB steps at the two band edges, then integrate once.
    // Each active brush costs constant time regardless of its bandwidth.
    let mut steps = [0.0; HALF + 2];
    let rate = sample_rate as f64;
    let t = center as f64 / rate;
    for b in brushes {
        let distance = (b.t0 - t).max(t - b.t1) * rate / HOP as f64;
        if distance >= 1.0 {
            continue;
        }
        let db = b.gain_db * feather(distance);
        let low = b.low_hz * N as f64 / rate;
        let high = b.high_hz * N as f64 / rate;
        let first = low.floor() as usize;
        let last = high.ceil() as usize;
        let left = db * feather(low - first as f64);
        let right = db * feather(last as f64 - high);
        steps[first] += left;
        steps[first + 1] += db - left;
        steps[last] -= db - right;
        steps[last + 1] -= right;
    }
    let mut db = 0.0;
    for (gain, step) in out.iter_mut().zip(steps) {
        db += step;
        *gain = 10.0_f64.powf(db.clamp(MIN_DB, MAX_DB) / 20.0);
    }
}

/// Apply all brushes in one analysis/synthesis pass. The result can exceed
/// full scale. Clipping or scaling belongs to the export policy.
pub fn apply(
    samples: &[Vec<f32>],
    sample_rate: u32,
    brushes: &[SpectralBrush],
) -> Result<Vec<Vec<f32>>, String> {
    let frames = check_audio(samples, sample_rate)?;
    for b in brushes {
        validate(b, sample_rate, frames)?;
    }
    if brushes.is_empty() {
        return Ok(samples.to_vec());
    }

    let mut analysis = Analysis::new();
    let inverse = FftPlanner::new().plan_fft_inverse(N);
    let mut scratch = vec![Complex64::default(); inverse.get_inplace_scratch_len()];
    let mut output = vec![vec![0.0_f32; frames]; samples.len()];
    let mut mask = [0.0; HALF + 1];
    // Include every window overlapping the file. With a quarter-window
    // hop, the four periodic Hann squares sum to 3/2 at *every* sample.
    let scale = 1.0 / (1.5 * N as f64);
    for end in (HOP..frames + N).step_by(HOP) {
        gains(
            brushes,
            end.saturating_sub(HALF).min(frames),
            sample_rate,
            &mut mask,
        );
        for (input, rendered) in samples.iter().zip(&mut output) {
            analysis.analyze(input, end);
            for (k, bin) in analysis.bins.iter_mut().enumerate() {
                *bin *= mask[k.min(N - k)];
            }
            inverse.process_with_scratch(&mut analysis.bins, &mut scratch);
            let overlap = &mut rendered[end.saturating_sub(N)..end.min(frames)];
            for (offset, sample) in overlap.iter_mut().enumerate() {
                let j = N.saturating_sub(end) + offset;
                *sample += (analysis.bins[j].re * analysis.window[j] * scale) as f32;
            }
        }
    }
    if output.iter().flatten().any(|x| !x.is_finite()) {
        return Err("render exceeds floating-point range".into());
    }
    Ok(output)
}

// Project a cell onto all overlapping pixels, including when zoomed in.
fn pixels(left: usize, right: usize, extent: usize, count: usize) -> std::ops::Range<usize> {
    let scale = count as f64 / extent as f64;
    let first = (left as f64 * scale).floor() as usize;
    let past = (right as f64 * scale).ceil() as usize;
    first..past.min(count)
}

/// Row-major grayscale, left to right in time, Nyquist at the top, DC at
/// the bottom. Each pixel shows the strongest bin/channel, -96..0 dBFS.
/// A bin-centered unit sine reads 0 dBFS in a complete interior window.
pub fn spectrum(
    samples: &[Vec<f32>],
    sample_rate: u32,
    width: usize,
    height: usize,
) -> Result<Vec<u8>, String> {
    let frames = check_audio(samples, sample_rate)?;
    if width == 0 || height == 0 || width.saturating_mul(height) > 16_777_216 {
        return Err("spectrum needs positive dimensions and at most 16 megapixels".into());
    }
    let mut image = vec![0u8; width * height];
    let mut analysis = Analysis::new();
    let rows: Vec<_> = (0..=HALF)
        .map(|bin| {
            let y = 2 * (HALF - bin);
            pixels(y.saturating_sub(1), y + 1, N, height)
        })
        .collect();
    for center in (0..frames + HOP / 2).step_by(HOP) {
        let columns = pixels(
            center.saturating_sub(HOP / 2),
            center + HOP / 2,
            frames,
            width,
        );
        for channel in samples {
            analysis.analyze(channel, center + HALF);
            for (k, (bin, ys)) in analysis.bins.iter().zip(&rows).enumerate() {
                // Correct for the Hann coherent gain and the omitted negative
                // frequencies. DC and Nyquist each occur only once.
                let factor = if k == 0 || k == HALF { 2.0 } else { 4.0 };
                let amplitude = bin.norm() * factor / N as f64;
                let db = (20.0 * amplitude.log10()).clamp(-96.0, 0.0);
                let level = ((db + 96.0) * 255.0 / 96.0).round() as u8;
                for y in ys.clone() {
                    let start = y * width;
                    for pixel in &mut image[start + columns.start..start + columns.end] {
                        *pixel = (*pixel).max(level);
                    }
                }
            }
        }
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 32768;

    fn full(frames: usize, gain_db: f64) -> SpectralBrush {
        SpectralBrush {
            t0: 0.0,
            t1: frames as f64 / RATE as f64,
            low_hz: 0.0,
            high_hz: RATE as f64 / 2.0,
            gain_db,
        }
    }

    fn sine(k: usize, i: usize) -> f32 {
        (TAU * (k * i) as f64 / N as f64).sin() as f32
    }

    #[test]
    fn wola_recovers_edges_short_files_and_partial_hops() {
        for len in [1, HOP - 1, HOP, HOP + 1, N - 1, N, 3 * N + 17] {
            let input: Vec<_> = (0..len)
                .map(|i| (i * 67 % 19) as f32 / 10.0 - 1.0)
                .collect();
            let channels = vec![input.clone(), vec![0.0; len]];
            let rendered = apply(&channels, RATE, &[full(len, 0.0)]).unwrap();
            assert_eq!(rendered[0].len(), len);
            assert_eq!(channels[1], rendered[1]);
            for (x, y) in input.iter().zip(&rendered[0]) {
                assert!((x - y).abs() < 2e-7);
            }
        }
    }

    #[test]
    fn gain_adds_then_clamps_and_leaves_peak_policy_to_export() {
        let source = vec![vec![1.0; 83]];
        for (deltas, expected) in [
            ([12.0, 12.0, -6.0], 12.0),
            ([-40.0, -38.0, 3.0], -60.0),
            ([12.0, 12.0, -20.0], 4.0),
        ] {
            let brushes = deltas.map(|db| full(83, db));
            let track = apply(&source, RATE, &brushes).unwrap();
            let target = 10.0_f32.powf(expected / 20.0);
            for &x in &track[0] {
                assert!((x / target - 1.0).abs() < 5e-7);
            }
        }
    }

    #[test]
    fn selected_tone_changes_only_in_the_requested_region() {
        let length = 12 * N;
        let input: Vec<_> = (0..length)
            .map(|i| 0.25 * (sine(50, i) + sine(135, i)))
            .collect();
        let brush = SpectralBrush {
            t0: 0.25,
            t1: 0.5,
            low_hz: 700.0,
            high_hz: 900.0,
            gain_db: -20.0,
        };
        let track = apply(
            &[input.clone(), input.iter().map(|x| -x).collect()],
            RATE,
            &[brush],
        )
        .unwrap();
        for (i, &x) in input.iter().enumerate() {
            assert_eq!(track[0][i], -track[1][i]);
            if (5 * N..7 * N).contains(&i) {
                let expected = 0.25 * (0.1 * sine(50, i) + sine(135, i));
                assert!((track[0][i] - expected).abs() < 3e-7);
            } else if !(3 * N..9 * N).contains(&i) {
                assert!((track[0][i] - x).abs() < 3e-7);
            }
        }
    }

    #[test]
    fn sub_bin_sub_hop_brush_feathers_in_both_dimensions() {
        let brush = SpectralBrush {
            t0: 0.5 * HOP as f64 / RATE as f64,
            t1: 0.6 * HOP as f64 / RATE as f64,
            low_hz: 8.0,
            high_hz: 9.0,
            gain_db: -40.0,
        };
        let mut out = [0.0; HALF + 1];
        gains(&[brush], 0, RATE, &mut out);
        assert!((20.0 * out[0].log10() + 10.0).abs() < 1e-12);
        assert!(out[1] < out[0]);
        assert!((out[2] - 1.0).abs() < 1e-12);
    }

    #[test]
    fn display_uses_peak_dbfs_top_down_and_keeps_opposite_channels() {
        let input: Vec<_> = (0..6 * N).map(|i| 0.5 * sine(128, i)).collect();
        let stereo = vec![input.clone(), input.iter().map(|x| -x).collect()];
        let image = spectrum(&stereo, RATE, 12, 256).unwrap();
        // 128/1024 of the way up the display. -6.02 dBFS maps to 239.
        assert_eq!(image[(255 - 32) * 12 + 6], 239);
        assert_eq!(image[32 * 12 + 6], 0);
        assert_eq!(image, spectrum(&[input], RATE, 12, 256).unwrap());
        assert_eq!(spectrum(&[vec![0.0]], RATE, 3, 2).unwrap(), vec![0; 6]);
    }

    #[test]
    fn bad_shapes_nonfinite_values_and_bad_geometry_fail_before_processing() {
        for bad in [
            vec![],
            vec![vec![]],
            vec![vec![f32::NAN]],
            vec![vec![0.0], vec![1.0, 2.0]],
            vec![vec![1.0]; 3],
        ] {
            assert!(apply(&bad, RATE, &[]).is_err());
            assert!(spectrum(&bad, RATE, 1, 1).is_err());
        }
        let source = [vec![0.0; 12]];
        assert!(spectrum(&source, RATE, usize::MAX, 2).is_err());
        assert!(spectrum(&source, RATE, 0, 2).is_err());
        assert!(apply(&source, 0, &[]).is_err());
        for b in [
            full(12, 12.1),
            full(12, f64::NAN),
            full(13, 0.0),
            SpectralBrush {
                low_hz: -1.0,
                ..full(12, 0.0)
            },
            SpectralBrush {
                t0: f64::NAN,
                ..full(12, 0.0)
            },
        ] {
            assert!(apply(&source, RATE, &[b]).is_err());
        }
    }
}
