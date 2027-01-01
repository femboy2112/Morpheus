//! A bounded additive source with sample-clock coordinates and explicit
//! phase. Complete and ranged renders share the same absolute phase law.
use crate::{json, wav::Clip};
use serde::{Deserialize, Serialize};
use std::f64::consts::{FRAC_PI_4, PI, TAU};

pub const OPERATOR: &str = "additive-chirp-v1";
pub const MAX_PATCH_BYTES: usize = 64 * 1024;
pub const MAX_PARTIALS: usize = 128;
const MAX_PARTIAL_FRAMES: usize = 16_000_000;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Patch {
    version: u32,
    sample_rate: u32,
    frames: usize,
    #[serde(deserialize_with = "json::named_vec")]
    partials: Vec<Partial>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Partial {
    start_frame: usize,
    end_frame: usize,
    start_hz: f64,
    end_hz: f64,
    phase_turns: f64,
    gain_db: f64,
    attack_frames: usize,
    release_frames: usize,
    pan: f64,
}

impl Patch {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_PATCH_BYTES {
            return Err("Additive patch exceeds 64 KiB".into());
        }
        let patch: Self = json::read_named(bytes).map_err(|e| format!("Invalid patch: {e}"))?;
        patch.validate()?;
        Ok(patch)
    }

    fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("Unsupported additive patch version".into());
        }
        if !(8_000..=96_000).contains(&self.sample_rate)
            || !(1..=30 * self.sample_rate as usize).contains(&self.frames)
        {
            return Err("Use a sample rate of 8 to 96 kHz and a duration up to 30 seconds".into());
        }
        if self.partials.len() > MAX_PARTIALS {
            return Err("Use at most 128 partials".into());
        }
        let mut work = 0;
        for (index, partial) in self.partials.iter().enumerate() {
            partial
                .validate(self.sample_rate, self.frames)
                .map_err(|e| format!("Partial {}: {e}", index + 1))?;
            work += partial.end_frame - partial.start_frame;
            if work > MAX_PARTIAL_FRAMES {
                return Err("Patch exceeds 16 million partial frames".into());
            }
        }
        Ok(())
    }

    pub fn render(&self) -> Result<Clip, String> {
        self.render_range(0, self.frames)
    }

    /// Render the half-open interval of absolute project frames.
    pub fn render_range(&self, start_frame: usize, end_frame: usize) -> Result<Clip, String> {
        self.validate()?;
        if !(start_frame < end_frame && end_frame <= self.frames) {
            return Err("Requested range must be nonempty and inside the patch".into());
        }
        let planes = self.render_planes(start_frame, end_frame - start_frame, |_, _| 0.0);
        Ok(Clip {
            rate: self.sample_rate,
            planes,
        })
    }

    /// Add the patch to a caller-owned stereo clip on the same sample clock.
    /// Keep both inputs unchanged and leave the final clipping policy to WAV export.
    pub fn render_over(&self, source: &Clip) -> Result<Clip, String> {
        self.validate()?;
        if source.rate != self.sample_rate
            || source.planes.len() != 2
            || source.planes.iter().any(|channel| {
                channel.len() != self.frames || channel.iter().any(|sample| !sample.is_finite())
            })
        {
            return Err(
                "Overlay source must be finite stereo with the patch's rate and frame count".into(),
            );
        }
        let planes = self.render_planes(0, self.frames, |ch, frame| source.planes[ch][frame]);
        Ok(Clip {
            rate: self.sample_rate,
            planes,
        })
    }

    fn render_planes(
        &self,
        start: usize,
        frames: usize,
        source_sample: impl Fn(usize, usize) -> f32,
    ) -> Vec<Vec<f32>> {
        let end = start + frames;
        let mut output: Vec<_> = (start..end)
            .map(|frame| {
                [
                    f64::from(source_sample(0, frame)),
                    f64::from(source_sample(1, frame)),
                ]
            })
            .collect();
        for partial in &self.partials {
            let first = partial.start_frame.max(start);
            let after_last = partial.end_frame.min(end);
            if first >= after_last {
                continue;
            }
            let scale = 10_f64.powf(partial.gain_db / 20.0);
            let (right, left) = ((partial.pan + 1.0) * FRAC_PI_4).sin_cos();
            let duration = partial.end_frame - partial.start_frame;
            let sweep_slope = (partial.end_hz - partial.start_hz) / (duration - 1) as f64;
            let seconds_per_frame = 1.0 / f64::from(self.sample_rate);
            for (frame, stereo) in
                (first..after_last).zip(&mut output[first - start..after_last - start])
            {
                let offset = frame - partial.start_frame;
                let t = offset as f64;
                let cycles = partial.phase_turns
                    + t * seconds_per_frame * (partial.start_hz + 0.5 * sweep_slope * t);
                let sample =
                    (TAU * cycles.fract()).sin() * scale * partial.envelope(offset, duration);
                stereo[0] += left * sample;
                stereo[1] += right * sample;
            }
        }

        let mut left = Vec::with_capacity(frames);
        let mut right = Vec::with_capacity(frames);
        for stereo in output {
            left.push(stereo[0] as f32);
            right.push(stereo[1] as f32);
        }
        vec![left, right]
    }
}

impl Partial {
    fn validate(&self, sample_rate: u32, frames: usize) -> Result<(), &'static str> {
        if self.start_frame >= self.end_frame || self.end_frame > frames {
            return Err("time bounds must increase within the patch");
        }
        let ceiling = f64::from(sample_rate) * 0.45;
        if ![self.start_hz, self.end_hz]
            .iter()
            .all(|&hz| hz > 0.0 && hz <= ceiling)
        {
            return Err("frequency endpoints must be positive and at most 45% of sample rate");
        }
        if !(0.0..1.0).contains(&self.phase_turns)
            || !(-120.0..=0.0).contains(&self.gain_db)
            || !(-1.0..=1.0).contains(&self.pan)
        {
            return Err("expected phase in [0, 1) turns, gain −120 to 0 dB, and pan −1 to +1");
        }
        if self.attack_frames < 2
            || self.release_frames < 2
            || self.attack_frames.saturating_add(self.release_frames)
                > self.end_frame - self.start_frame
        {
            return Err(
                "attack and release need at least two frames each and must fit without overlap",
            );
        }
        Ok(())
    }

    fn envelope(&self, offset: usize, duration: usize) -> f64 {
        if offset < self.attack_frames {
            raised_cosine(offset, self.attack_frames)
        } else if offset >= duration - self.release_frames {
            raised_cosine(duration - offset - 1, self.release_frames)
        } else {
            1.0
        }
    }
}

fn raised_cosine(from_edge: usize, ramp_frames: usize) -> f64 {
    let proportion = from_edge as f64 / (ramp_frames - 1) as f64;
    (1.0 - (PI * proportion).cos()) * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    fn partial() -> Partial {
        Partial {
            start_frame: 100,
            end_frame: 12_100,
            start_hz: 1000.,
            end_hz: 1000.,
            phase_turns: 0.25,
            gain_db: -6.,
            attack_frames: 100,
            release_frames: 100,
            pan: -1.,
        }
    }

    fn patch(partials: Vec<Partial>) -> Patch {
        Patch {
            version: 1,
            sample_rate: 48_000,
            frames: 16_000,
            partials,
        }
    }

    #[test]
    fn pitch_envelope_duration_and_pan_match_independent_controls() {
        let voice = partial();
        let start = voice.start_frame;
        let end = voice.end_frame;
        let clip = patch(vec![voice]).render().unwrap();
        let left = &clip.planes[0];
        let right = &clip.planes[1];
        assert!(left[..=start].iter().all(|&x| x == 0.0));
        assert!(left[end - 1..].iter().all(|&x| x == 0.0));
        assert!(right.iter().all(|&x| x == 0.0));
        let projection = (480..5280)
            .map(|i| f64::from(left[i + start]) * (TAU * i as f64 / 48.0).cos())
            .sum::<f64>()
            / 2400.;
        assert!((projection - 0.501_187_233_6).abs() < 2e-8, "{projection}");
        assert!((left[start + 48] / left[start + 144] - 0.476_209).abs() < 0.001);
        assert!((left[start + 11_952] / left[start + 11_856] - 0.460_378).abs() < 0.001);
        // A center voice divides power evenly between channels.
        let centered = patch(vec![Partial {
            pan: 0.,
            ..partial()
        }])
        .render()
        .unwrap();
        assert!((centered.planes[0][start + 144] - centered.planes[1][start + 144]).abs() < 1e-7);
        assert!((centered.planes[0][start + 144] * 2_f32.sqrt() - left[start + 144]).abs() < 1e-7);
    }

    #[test]
    fn glides_and_late_seek_are_consistent() {
        let patch = Patch {
            sample_rate: 24_000,
            frames: 480_000,
            partials: vec![
                Partial {
                    start_frame: 0,
                    end_frame: 480_000,
                    start_hz: 240.375,
                    end_hz: 960.5,
                    ..partial()
                },
                Partial {
                    pan: 0.55,
                    ..partial()
                },
            ],
            ..patch(Vec::new())
        };
        let clip = patch.render().unwrap();
        let count_upward =
            |slice: &[f32]| slice.windows(2).filter(|w| w[0] < 0. && w[1] >= 0.).count();
        let early = count_upward(&clip.planes[0][24_000..48_000]);
        let late = count_upward(&clip.planes[0][432_000..456_000]);
        assert!((293..=296).contains(&early), "{early}");
        assert!((905..=908).contains(&late), "{late}");
        let seeks = [
            (0, 89),
            (8100, 13_801),
            (40_301, 40_302),
            (401_523, 480_000),
        ];
        for (start, end) in seeks {
            let seek = patch.render_range(start, end).unwrap();
            for ch in 0..2 {
                assert_eq!(seek.planes[ch], clip.planes[ch][start..end]);
            }
        }
    }

    #[test]
    fn overlay_preserves_original_and_empty_patch_passes_through() {
        let empty = patch(Vec::new());
        let original = Clip {
            rate: 48_000,
            planes: vec![vec![0.25; 16_000], vec![-0.25; 16_000]],
        };
        assert_eq!(
            empty.render_over(&original).unwrap().planes,
            original.planes
        );
        let voice = patch(vec![partial()]);
        let overlay = voice.render_over(&original).unwrap();
        assert_eq!(overlay.planes[1], original.planes[1]);
        assert_eq!(overlay.planes[0][100], 0.25);
        assert!((overlay.planes[0][244] - 0.751_187_2).abs() < 1e-7);
        assert!(original.planes[0].iter().all(|&x| x == 0.25));
        assert!(voice
            .render_over(&Clip {
                rate: 24_000,
                planes: original.planes
            })
            .is_err());
    }

    #[test]
    fn patch_rejects_out_of_band_nonfinite_overflow_and_unbounded_work() {
        assert!(patch(vec![Partial {
            end_hz: 21_600.,
            ..partial()
        }])
        .validate()
        .is_ok());
        assert!(patch(vec![Partial {
            end_hz: 21_601.,
            ..partial()
        }])
        .render()
        .is_err());
        assert!(patch(vec![Partial {
            pan: f64::NAN,
            ..partial()
        }])
        .render()
        .is_err());
        assert!(patch(vec![Partial {
            attack_frames: usize::MAX,
            ..partial()
        }])
        .render()
        .is_err());
        let heavy = Patch {
            frames: 1_440_000,
            partials: vec![
                Partial {
                    start_frame: 0,
                    end_frame: 1_440_000,
                    ..partial()
                };
                16
            ],
            ..patch(Vec::new())
        };
        assert!(heavy.render().unwrap_err().contains("partial frames"));
        assert!(Patch::read(&vec![b' '; MAX_PATCH_BYTES + 1]).is_err());
        assert!(Patch::read(br#"{"version":1,"sample_rate":48000,"frames":4,"partials":[[0,4,1000,1000,0,0,2,2,0]]}"#).is_err());
    }
}
