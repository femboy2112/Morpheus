//! Absolute musical beat boundaries on a sample clock.
use crate::json::{named, named_vec, read_named};
use serde::{Deserialize, Serialize};

pub const MAX_CLOCK_BYTES: usize = 128 * 1024;
pub const CLOCK_OPERATOR: &str = "rational-tempo-clock-v1";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Beat {
    numerator: u32,
    denominator: u32,
}

impl Beat {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (u64::from(self.numerator) * u64::from(other.denominator))
            .cmp(&(u64::from(other.numerator) * u64::from(self.denominator)))
    }

    fn frames_since(&self, start: &Self, tempo: u32, rate: u32) -> Ratio {
        let a = u128::from(self.numerator) * u128::from(start.denominator);
        let b = u128::from(start.numerator) * u128::from(self.denominator);
        let denominator = u128::from(self.denominator) * u128::from(start.denominator) * 1_000_000;
        Ratio::new((a - b) * u128::from(tempo) * u128::from(rate), denominator)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Segment {
    #[serde(deserialize_with = "named")]
    beat: Beat,
    microseconds_per_beat: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Schedule {
    version: u32,
    sample_rate: u32,
    #[serde(deserialize_with = "named_vec")]
    tempo: Vec<Segment>,
    #[serde(deserialize_with = "named_vec")]
    boundaries: Vec<Beat>,
}

#[derive(Clone, Copy)]
struct Ratio {
    numerator: u128,
    denominator: u128,
}

fn gcd(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl Ratio {
    fn new(numerator: u128, denominator: u128) -> Self {
        let divisor = gcd(numerator, denominator);
        Self {
            numerator: numerator / divisor,
            denominator: denominator / divisor,
        }
    }

    fn add(self, other: Self) -> Option<Self> {
        let divisor = gcd(self.denominator, other.denominator);
        let a = self.denominator / divisor;
        let b = other.denominator / divisor;
        let numerator = self
            .numerator
            .checked_mul(b)?
            .checked_add(other.numerator.checked_mul(a)?)?;
        Some(Self::new(numerator, a.checked_mul(other.denominator)?))
    }

    fn boundary(self, beat: Beat) -> Boundary {
        let whole = self.numerator / self.denominator;
        let rest = self.numerator % self.denominator;
        let round_up = rest >= self.denominator.div_ceil(2);
        let residual = if round_up {
            format!("-{}", self.denominator - rest)
        } else {
            rest.to_string()
        };
        Boundary {
            beat,
            frame: (whole + u128::from(round_up)).to_string(),
            residual_numerator: residual,
            residual_denominator: self.denominator.to_string(),
        }
    }
}

#[derive(Serialize)]
pub struct ScheduleReport {
    operator: &'static str,
    sample_rate: u32,
    boundaries: Vec<Boundary>,
}

#[derive(Serialize)]
struct Boundary {
    beat: Beat,
    frame: String,
    residual_numerator: String,
    residual_denominator: String,
}

pub fn schedule(bytes: &[u8]) -> Result<ScheduleReport, String> {
    if bytes.len() > MAX_CLOCK_BYTES {
        return Err("Clock input exceeds 128 KiB".into());
    }
    let input: Schedule = read_named(bytes).map_err(|e| format!("Invalid clock input: {e}"))?;
    if input.version != 1 || !(8_000..=96_000).contains(&input.sample_rate) {
        return Err("Expected clock version 1 and a sample rate of 8000–96000 Hz".into());
    }
    if !(1..=128).contains(&input.tempo.len()) || !(1..=4096).contains(&input.boundaries.len()) {
        return Err("Expected 1–128 tempo segments and 1–4096 boundaries".into());
    }
    if input.tempo[0].beat.numerator != 0
        || input.tempo.iter().any(|s| {
            s.beat.denominator == 0 || !(10_000..=60_000_000).contains(&s.microseconds_per_beat)
        })
        || input
            .tempo
            .windows(2)
            .any(|pair| !pair[0].beat.cmp(&pair[1].beat).is_lt())
    {
        return Err("Tempo must start at zero, increase strictly, and use 10000–60000000 microseconds per beat".into());
    }
    if input.boundaries.iter().any(|beat| beat.denominator == 0)
        || input
            .boundaries
            .windows(2)
            .any(|pair| pair[0].cmp(&pair[1]).is_gt())
    {
        return Err("Boundaries must be nondecreasing beats with nonzero denominators".into());
    }

    let mut segment = 0;
    let mut elapsed = Ratio::new(0, 1);
    let mut boundaries = Vec::with_capacity(input.boundaries.len());
    for beat in input.boundaries {
        while let Some(next) = input
            .tempo
            .get(segment + 1)
            .filter(|next| !next.beat.cmp(&beat).is_gt())
        {
            let start = &input.tempo[segment];
            let interval =
                next.beat
                    .frames_since(&start.beat, start.microseconds_per_beat, input.sample_rate);
            elapsed = elapsed
                .add(interval)
                .ok_or("Tempo map exceeds clock arithmetic bounds")?;
            segment += 1;
        }
        let start = &input.tempo[segment];
        let interval =
            beat.frames_since(&start.beat, start.microseconds_per_beat, input.sample_rate);
        boundaries.push(
            elapsed
                .add(interval)
                .ok_or("Boundary exceeds clock arithmetic bounds")?
                .boundary(beat),
        );
    }
    Ok(ScheduleReport {
        operator: CLOCK_OPERATOR,
        sample_rate: input.sample_rate,
        boundaries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accumulates_absolute_fractions_across_two_tempo_changes() {
        let boundaries = (0..=12)
            .map(|n| json!({"numerator": n, "denominator": 6}))
            .chain(std::iter::once(json!({"numerator": 2, "denominator": 1})))
            .collect::<Vec<_>>();
        let score = json!({
            "version": 1,
            "sample_rate": 8000,
            "tempo": [
                {"beat":{"numerator":0,"denominator":1},"microseconds_per_beat":500000},
                {"beat":{"numerator":1,"denominator":2},"microseconds_per_beat":333333},
                {"beat":{"numerator":1,"denominator":1},"microseconds_per_beat":250000}
            ],
            "boundaries": boundaries
        });
        let result = schedule(&serde_json::to_vec(&score).unwrap()).unwrap();
        let frames = result
            .boundaries
            .iter()
            .map(|b| b.frame.as_str())
            .collect::<Vec<_>>();
        // Values derived from 2000 + 8000/6 * 0.333333 seconds per subdivision
        // in the middle segment, with a further 2000 frames per beat after it.
        assert_eq!(
            frames,
            [
                "0", "667", "1333", "2000", "2444", "2889", "3333", "3667", "4000", "4333", "4667",
                "5000", "5333", "5333"
            ]
        );
        assert_eq!(result.boundaries[1].residual_numerator, "-1");
        assert_eq!(result.boundaries[1].residual_denominator, "3");
        assert_eq!(result.boundaries[1].beat.denominator, 6);
    }

    #[test]
    fn half_frame_ties_round_forward() {
        let half = Ratio::new(5, 2).boundary(Beat {
            numerator: 1,
            denominator: 1,
        });
        assert_eq!(half.frame, "3");
        assert_eq!(half.residual_numerator, "-1");
        assert_eq!(half.residual_denominator, "2");
    }

    #[test]
    fn rejects_malformed_tempo_and_boundaries() {
        let mut score = json!({
            "version": 1,
            "sample_rate": 8000,
            "tempo": [
                {"beat":{"numerator":0,"denominator":1},"microseconds_per_beat":500000},
                {"beat":{"numerator":2,"denominator":3},"microseconds_per_beat":333333}
            ],
            "boundaries": [{"numerator": 1, "denominator": 1}]
        });
        score["tempo"][1]["beat"]["numerator"] = json!(0);
        assert!(schedule(&serde_json::to_vec(&score).unwrap()).is_err());
        score["tempo"][1]["beat"]["numerator"] = json!(2);
        score["boundaries"][0]["denominator"] = json!(0);
        assert!(schedule(&serde_json::to_vec(&score).unwrap()).is_err());
        score["boundaries"][0] = json!([1, 1]);
        assert!(schedule(&serde_json::to_vec(&score).unwrap()).is_err());
    }
}
