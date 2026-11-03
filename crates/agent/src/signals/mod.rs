//! What the computer reports (D48): whether someone is using it. "In use"
//! means input in the last 5 minutes and the screen unlocked. Mic and
//! camera aren't watched.
//!
//! One cheap check every 30 s reads idle time and the lock state together
//! (the budget's "about 2 wake-ups a minute"); presence is sent only when
//! it changes. The same tick notices sleep: if far more wall-clock time
//! passed than the tick, the computer slept, and the hub connection is
//! re-made at once instead of waiting for it to time out.

use lockdown_protocol::AgentPresence;
use std::time::{Duration, SystemTime};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as os;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as os;
#[cfg(not(any(windows, target_os = "macos")))]
mod os {
    /// Development builds elsewhere: always in use.
    pub fn idle_secs() -> Option<u64> {
        Some(0)
    }
    pub fn locked() -> bool {
        false
    }
}

const TICK: Duration = Duration::from_secs(30);
const IDLE_LIMIT: u64 = 5 * 60;

pub fn in_use(idle_secs: Option<u64>, locked: bool) -> bool {
    // If idle time can't be read, fall back to the lock state alone.
    !locked && idle_secs.is_none_or(|s| s < IDLE_LIMIT)
}

/// More than three ticks of wall-clock time in one tick means a sleep.
pub fn slept(wall: Duration) -> bool {
    wall > TICK * 3
}

pub fn read() -> AgentPresence {
    AgentPresence {
        in_use: in_use(os::idle_secs(), os::locked()),
    }
}

pub fn spawn(
    on_change: impl Fn(AgentPresence) + Send + 'static,
    on_wake: impl Fn() + Send + 'static,
) {
    std::thread::Builder::new()
        .name("signals".into())
        .stack_size(64 * 1024)
        .spawn(move || {
            let mut last = read();
            on_change(last);
            let mut wall = SystemTime::now();
            loop {
                std::thread::sleep(TICK);
                let now = SystemTime::now();
                if slept(now.duration_since(wall).unwrap_or_default()) {
                    on_wake();
                }
                wall = now;
                let p = read();
                if p != last {
                    on_change(p);
                    last = p;
                }
            }
        })
        .expect("signals thread");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_use_needs_recent_input_and_no_lock() {
        assert!(in_use(Some(10), false));
        assert!(!in_use(Some(10), true));
        assert!(!in_use(Some(301), false));
        assert!(in_use(None, false));
    }

    #[test]
    fn a_long_gap_is_a_sleep() {
        assert!(!slept(Duration::from_secs(31)));
        assert!(slept(Duration::from_secs(600)));
    }
}
