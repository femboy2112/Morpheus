//! Deliberately narrow WAV interchange. Unknown ancillary chunks are skipped.
//! All input lengths are checked before allocating channel buffers.
pub const MAX_BYTES: usize = 12 * 1024 * 1024;

#[derive(Debug)]
pub struct Clip {
    pub rate: u32,
    pub planes: Vec<Vec<f32>>,
}

pub struct Encoding {
    pub bytes: Vec<u8>,
    pub peak: f32,
    pub clipped_samples: usize,
}

fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}

pub fn decode(b: &[u8]) -> Result<Clip, String> {
    if b.len() > MAX_BYTES || b.len() < 12 || &b[..4] != b"RIFF" || &b[8..12] != b"WAVE" {
        return Err("Expected a RIFF/WAVE file up to 12 MiB".into());
    }
    if le32(&b[4..]) as usize != b.len() - 8 {
        return Err("WAV length does not match the RIFF header".into());
    }
    let mut chunks = &b[12..];
    let (mut format, mut pcm) = (None, None);
    while !chunks.is_empty() {
        if chunks.len() < 8 {
            return Err("Truncated chunk header".into());
        }
        let n = le32(&chunks[4..]) as usize;
        let body = &chunks[8..];
        if n > body.len() || n + (n & 1) > body.len() {
            return Err("Truncated chunk or missing pad byte".into());
        }
        match &chunks[..4] {
            b"fmt " if format.is_none() => format = Some(&body[..n]),
            b"data" if pcm.is_none() => pcm = Some(&body[..n]),
            b"fmt " | b"data" => return Err("Duplicate fmt or data chunk".into()),
            _ => (),
        }
        chunks = &body[n + (n & 1)..];
    }
    let f = format.ok_or("Missing WAV format")?;
    let data = pcm.ok_or("Missing WAV samples")?;
    if f.len() < 16 || le16(f) != 1 || le16(&f[14..]) != 16 {
        return Err("Choose a standard 16-bit PCM WAV (format tag 1)".into());
    }
    let channels = le16(&f[2..]) as usize;
    let rate = le32(&f[4..]);
    if !(1..=2).contains(&channels) || !(8_000..=96_000).contains(&rate) {
        return Err("Use mono or stereo between 8 and 96 kHz".into());
    }
    let align = 2 * channels;
    let count = data.len() / align;
    if le16(&f[12..]) as usize != align
        || le32(&f[8..]) != rate * align as u32
        || count * align != data.len()
    {
        return Err("Invalid WAV block alignment or byte rate".into());
    }
    if count == 0 || count > 30 * rate as usize {
        return Err("Choose a nonempty recording up to 30 seconds".into());
    }
    let mut planes: Vec<_> = (0..channels).map(|_| Vec::with_capacity(count)).collect();
    for frame in data.chunks_exact(align) {
        for (plane, sample) in planes.iter_mut().zip(frame.as_chunks::<2>().0) {
            plane.push((le16(sample) as i16) as f32 / 32768.);
        }
    }
    Ok(Clip { rate, planes })
}

pub fn encode(clip: &Clip) -> Result<Encoding, String> {
    encode_planes(clip.rate, &clip.planes)
}

pub fn encode_planes(rate: u32, planes: &[Vec<f32>]) -> Result<Encoding, String> {
    let channels = planes.len();
    let frames = planes.first().map_or(0, Vec::len);
    if !(1..=2).contains(&channels)
        || !(8_000..=96_000).contains(&rate)
        || frames == 0
        || frames > 30 * rate as usize
        || planes.iter().any(|p| p.len() != frames)
    {
        return Err("Invalid output shape or sample rate".into());
    }
    let align = 2 * channels as u16;
    let n = frames as u32 * align as u32;
    let mut bytes = Vec::with_capacity(n as usize + 44);
    bytes.extend(b"RIFF");
    bytes.extend((36 + n).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16u32.to_le_bytes());
    bytes.extend(1u16.to_le_bytes());
    bytes.extend((channels as u16).to_le_bytes());
    bytes.extend(rate.to_le_bytes());
    bytes.extend((rate * align as u32).to_le_bytes());
    bytes.extend(align.to_le_bytes());
    bytes.extend(16u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(n.to_le_bytes());
    let mut peak = 0.0f32;
    let mut clipped_samples = 0;
    for i in 0..frames {
        for plane in planes {
            let x = plane[i];
            if !x.is_finite() {
                return Err("Non-finite output sample".into());
            }
            peak = peak.max(x.abs());
            let q = (x * 32768.).round();
            clipped_samples += usize::from(!(-32768.0..=32767.0).contains(&q));
            bytes.extend((q as i16).to_le_bytes());
        }
    }
    Ok(Encoding {
        bytes,
        peak,
        clipped_samples,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tiny() -> Vec<u8> {
        encode(&Clip {
            rate: 44100,
            planes: vec![vec![0., -1., 0.5]],
        })
        .unwrap()
        .bytes
    }
    #[test]
    fn bad_lengths_and_truncation() {
        let b = tiny();
        for end in 0..b.len() {
            let mut truncated = b[..end].to_vec();
            if end >= 12 {
                truncated[4..8].copy_from_slice(&((end - 8) as u32).to_le_bytes());
            }
            assert!(decode(&truncated).is_err());
        }
        for at in [4, 16, 40] {
            let mut x = b.clone();
            x[at..at + 4].fill(255);
            assert!(decode(&x).is_err());
        }
    }
    #[test]
    fn odd_metadata_chunks() {
        let mut b = tiny();
        b.splice(12..12, b"JUNK\x01\0\0\0a\0".iter().copied());
        let len = (b.len() - 8) as u32;
        b[4..8].copy_from_slice(&len.to_le_bytes());
        assert_eq!(decode(&b).unwrap().planes[0], [0., -1., 0.5]);
    }
}
