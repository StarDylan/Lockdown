//! The CODE RED alarm sound. It's synthesised into a WAV in memory (built
//! into the binary, no asset file) and the audio device is opened only
//! while it plays (`desktop-agent.md`).

use std::sync::OnceLock;

const RATE: u32 = 22_050;

/// One second of a two-tone siren (880 Hz then 660 Hz), 16-bit mono WAV,
/// played in a loop.
pub fn siren() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let half = RATE as usize / 2;
        let samples: Vec<i16> = (0..RATE as usize)
            .map(|i| {
                let f = if i < half { 880.0 } else { 660.0 };
                let t = i as f32 / RATE as f32;
                // Short fades at each tone change avoid clicks.
                let k = i % half;
                let fade = (k.min(half - k) as f32 / 220.0).min(1.0);
                let v = (t * f * std::f32::consts::TAU).sin() * 0.45 * fade;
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
}
