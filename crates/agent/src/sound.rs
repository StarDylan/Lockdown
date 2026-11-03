//! The CODE RED alarm sound. It's synthesised into a WAV in memory (built
//! into the binary, no asset file) and the audio device is opened only
//! while it plays (`desktop-agent.md`).

use std::sync::OnceLock;

const RATE: u32 = 22_050;

/// Peak loudness, out of 1. Quieter than a system alert at full volume.
const VOLUME: f32 = 0.22;
/// Fade in and out of each tone. Long enough to soften the edges.
const FADE: usize = RATE as usize / 25;

/// One second of a gentle two-tone siren (A4 then F#4, softened edges),
/// 16-bit mono WAV, played in a loop.
pub fn siren() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let half = RATE as usize / 2;
        let samples: Vec<i16> = (0..RATE as usize)
            .map(|i| {
                let f = if i < half { 440.0 } else { 370.0 };
                let t = i as f32 / RATE as f32;
                let k = i % half;
                // A smooth (raised-cosine) fade at each tone change.
                let edge = (k.min(half - 1 - k) as f32 / FADE as f32).min(1.0);
                let fade = 0.5 - 0.5 * (edge * std::f32::consts::PI).cos();
                let v = (t * f * std::f32::consts::TAU).sin() * VOLUME * fade;
                (v * i16::MAX as f32) as i16
            })
            .collect();
        wav(&samples)
    })
}

fn wav(samples: &[i16]) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // mono
    b.extend_from_slice(&RATE.to_le_bytes());
    b.extend_from_slice(&(RATE * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

#[cfg(test)]
mod tests {
    #[test]
    fn siren_is_a_one_second_wav() {
        let w = super::siren();
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..12], b"WAVE");
        assert_eq!(w.len(), 44 + 2 * super::RATE as usize);
    }

    #[test]
    fn siren_is_soft_and_starts_silent() {
        let w = super::siren();
        let s: Vec<i16> = w[44..]
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        let peak = s.iter().map(|v| v.unsigned_abs()).max().unwrap();
        assert!(peak <= (0.23 * i16::MAX as f32) as u16, "{peak}");
        // Silent at the loop point and the tone change: no clicks.
        assert_eq!(s[0], 0);
        assert!(s[s.len() / 2].unsigned_abs() < 50);
    }
}
