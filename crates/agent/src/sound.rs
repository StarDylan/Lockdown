//! The CODE RED sound, made like a short piece of stage music rather than
//! a buzzer: an opening (three timpani strokes and a swelling D minor
//! chord), then a slow loop that alternates two brass-like chords every
//! two seconds (D minor, then B♭ major) over a low D drone, each marked by
//! a soft drum stroke. It's all synthesised into WAVs in memory (no asset
//! files), and the audio device is opened only while it plays
//! (`desktop-agent.md`).

use std::cell::{Cell, RefCell};
use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;
use std::time::Duration;

const RATE: u32 = 22_050;
/// Peak loudness, out of 1: well below a system alert at full volume.
const VOLUME: f32 = 0.24;
const INTRO_SECS: f32 = 4.0;
const LOOP_SECS: f32 = 4.0;

const D2: f32 = 73.5; // 294 cycles in the 4 s loop, so it joins up
const A1: f32 = 55.0;
const D_MINOR: [f32; 4] = [146.83, 174.61, 220.0, 293.66];
const B_FLAT: [f32; 4] = [116.54, 146.83, 174.61, 233.08];

thread_local! {
    static PLAYING: Cell<bool> = const { Cell::new(false) };
    static NEXT: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

/// Starts the opening, then the loop. Does nothing if it's already going.
pub fn start() {
    if PLAYING.replace(true) {
        return;
    }
    crate::platform::play(intro(), false);
    let t = slint::Timer::default();
    t.start(
        slint::TimerMode::SingleShot,
        Duration::from_secs_f32(INTRO_SECS),
        || crate::platform::play(alarm_loop(), true),
    );
    NEXT.with(|n| *n.borrow_mut() = Some(t));
}

pub fn stop() {
    NEXT.with(|n| n.borrow_mut().take());
    if PLAYING.replace(false) {
        crate::platform::stop();
    }
}

/// Played once.
pub fn intro() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        render(INTRO_SECS, |t| {
            let mut v = timpani(t, 0.0, D2) + timpani(t, 0.45, D2) + timpani(t, 0.9, A1);
            // The chord swells from 1.2 s and dies away by the end.
            let swell = smooth((t - 1.2) / 2.4) * smooth((INTRO_SECS - t) / 0.4);
            v += brass(t, &D_MINOR, 1.2) * swell * 0.9;
            v
        })
    })
}

/// Played in a loop after the opening.
pub fn alarm_loop() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| {
        let half = LOOP_SECS / 2.0;
        render(LOOP_SECS, |t| {
            let (chord, start) = if t < half {
                (&D_MINOR, 0.0)
            } else {
                (&B_FLAT, half)
            };
            let local = t - start;
            // Each chord breathes in and out, silent where they meet.
            let env = smooth(local / 0.35) * smooth((half - local) / 0.45);
            let drone = (t * D2 * TAU).sin() * 0.18;
            brass(t, chord, start) * env + drone + timpani(t, start, D2) * 0.6
        })
    })
}

/// A rounded brass-like voice: a few harmonics, falling off, with a
/// gentle vibrato that comes in after the note starts.
fn brass(t: f32, chord: &[f32], from: f32) -> f32 {
    let held = (t - from).max(0.0);
    let vib = 1.0 + 0.004 * (held * 5.0 * TAU).sin() * smooth(held / 0.6);
    let mut v = 0.0;
    for f in chord {
        for n in 1..=5 {
            let n = n as f32;
            v += (t * f * n * vib * TAU).sin() / n.powf(1.6);
        }
    }
    v / chord.len() as f32
}

/// A soft drum stroke at `at` seconds: a falling low tone plus a short
/// brush of noise.
fn timpani(t: f32, at: f32, f: f32) -> f32 {
    let d = t - at;
    if !(0.0..2.0).contains(&d) {
        return 0.0;
    }
    let attack = smooth(d / 0.004);
    let pitch = f * (1.0 + 0.25 * (-d * 25.0).exp());
    let body = (d * pitch * TAU).sin() * (-d * 2.5).exp();
    let noise = hash(((t * RATE as f32) as u32).wrapping_add(at.to_bits())) * (-d * 45.0).exp();
    (body * 1.4 + noise * 0.25) * attack
}

/// 0 below 0, 1 above 1, an S-curve between.
fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    0.5 - 0.5 * (x * PI).cos()
}

/// Repeatable noise in -1..1.
fn hash(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    x as f32 / u32::MAX as f32 * 2.0 - 1.0
}

/// Samples `f` over `secs` and scales it so its loudest point is `VOLUME`.
fn render(secs: f32, f: impl Fn(f32) -> f32) -> Vec<u8> {
    let n = (secs * RATE as f32) as usize;
    let raw: Vec<f32> = (0..n).map(|i| f(i as f32 / RATE as f32)).collect();
    let peak = raw.iter().fold(0.0f32, |m, v| m.max(v.abs())).max(1e-6);
    let k = VOLUME / peak * i16::MAX as f32;
    let samples: Vec<i16> = raw.iter().map(|v| (v * k) as i16).collect();
    wav(&samples)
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
    use super::*;

    fn samples(w: &[u8]) -> Vec<i16> {
        w[44..]
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect()
    }

    #[test]
    fn both_parts_are_four_second_wavs() {
        for w in [intro(), alarm_loop()] {
            assert_eq!(&w[..4], b"RIFF");
            assert_eq!(&w[8..12], b"WAVE");
            assert_eq!(w.len(), 44 + 2 * 4 * RATE as usize);
        }
    }

    #[test]
    fn soft_and_without_clicks() {
        let max = (VOLUME * i16::MAX as f32) as u16 + 1;
        for w in [intro(), alarm_loop()] {
            let s = samples(w);
            assert!(s.iter().all(|v| v.unsigned_abs() <= max));
        }
        // The loop joins up: its end runs into its start.
        let s = samples(alarm_loop());
        let jump = (s[s.len() - 1] as i32 - s[0] as i32).abs();
        assert!(jump < 400, "{jump}");
        // The opening ends quietly, where the loop takes over.
        let s = samples(intro());
        assert!(s[s.len() - 1].unsigned_abs() < 400);
    }

    /// `LOCKDOWN_SOUND_OUT=dir cargo test -p lockdown-agent --no-default-features
    /// -- --ignored write_sound` writes the two parts out to listen to.
    #[test]
    #[ignore]
    fn write_sound() {
        let dir = std::path::PathBuf::from(std::env::var("LOCKDOWN_SOUND_OUT").unwrap());
        std::fs::write(dir.join("intro.wav"), intro()).unwrap();
        std::fs::write(dir.join("loop.wav"), alarm_loop()).unwrap();
    }
}
