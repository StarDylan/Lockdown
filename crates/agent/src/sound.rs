//! The CODE RED sound: a slow sci-fi siren, one "whoop" (a quick rise, then
//! a long fall) every `BEAT`. It fades in once (`code-red-intro.wav`, four
//! whoops), then loops six whoops (`code-red-loop.wav`) until acked. The
//! takeover's strobe follows the same beat (`takeover.slint`).
//!
//! Both are cut from "siren" in Owlish Media's Sound Effects Pack, via the
//! public-domain collection EternityForest/Free-SFX (CC0; see
//! `assets/README.md`). They're built into the binary, so the agent stays
//! one file, and the audio device is opened only while they play.

use std::cell::{Cell, RefCell};
use std::time::Duration;

const INTRO: &[u8] = include_bytes!("../assets/code-red-intro.wav");
const LOOP: &[u8] = include_bytes!("../assets/code-red-loop.wav");

const RATE: u64 = 22_050;
/// Samples per whoop. Both files are cut on whoop boundaries.
const BEAT_SAMPLES: u64 = 18_942;
/// One whoop, about 0.86 s.
pub const BEAT: Duration = Duration::from_micros(BEAT_SAMPLES * 1_000_000 / RATE);

thread_local! {
    static PLAYING: Cell<bool> = const { Cell::new(false) };
    static NEXT: RefCell<Option<slint::Timer>> = const { RefCell::new(None) };
}

fn length(wav: &[u8]) -> Duration {
    let samples = (wav.len() as u64 - 44) / 2;
    Duration::from_micros(samples * 1_000_000 / RATE)
}

/// Starts the fade-in, then the loop. Does nothing if it's already going.
pub fn start() {
    if PLAYING.replace(true) {
        return;
    }
    crate::platform::play(INTRO, false);
    let t = slint::Timer::default();
    t.start(slint::TimerMode::SingleShot, length(INTRO), || {
        crate::platform::play(LOOP, true)
    });
    NEXT.with(|n| *n.borrow_mut() = Some(t));
}

pub fn stop() {
    NEXT.with(|n| n.borrow_mut().take());
    if PLAYING.replace(false) {
        crate::platform::stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(w: &[u8]) -> (u16, u32, u16) {
        let u16_at = |i: usize| u16::from_le_bytes([w[i], w[i + 1]]);
        let rate = u32::from_le_bytes([w[24], w[25], w[26], w[27]]);
        (u16_at(22), rate, u16_at(34))
    }

    #[test]
    fn both_files_are_mono_16_bit_at_the_rate() {
        for w in [INTRO, LOOP] {
            assert_eq!(&w[..4], b"RIFF");
            assert_eq!(&w[36..40], b"data");
            assert_eq!(header(w), (1, RATE as u32, 16));
        }
    }

    #[test]
    fn both_are_whole_beats_so_the_strobe_stays_in_step() {
        assert_eq!((INTRO.len() as u64 - 44) / 2, 4 * BEAT_SAMPLES);
        assert_eq!((LOOP.len() as u64 - 44) / 2, 6 * BEAT_SAMPLES);
        assert_eq!(BEAT.as_millis(), 859);
    }
}
