//! Clock, 12-hour time formatting (D32) and Grafana duration strings.

use chrono::{DateTime, Local, TimeZone, Utc};
#[cfg(test)]
use std::sync::atomic::{AtomicI64, Ordering};

/// Unix milliseconds.
pub type Millis = i64;

pub const SECOND: Millis = 1_000;
pub const MINUTE: Millis = 60 * SECOND;

pub trait Clock: Send + Sync {
    fn now(&self) -> Millis;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Millis {
        Utc::now().timestamp_millis()
    }
}

/// A clock tests move by hand.
#[cfg(test)]
pub struct FakeClock(AtomicI64);

#[cfg(test)]
impl FakeClock {
    pub fn new(start: Millis) -> Self {
        FakeClock(AtomicI64::new(start))
    }
    pub fn advance(&self, by: Millis) {
        self.0.fetch_add(by, Ordering::SeqCst);
    }
}

#[cfg(test)]
impl Clock for FakeClock {
    fn now(&self) -> Millis {
        self.0.load(Ordering::SeqCst)
    }
}

pub fn local(ms: Millis) -> DateTime<Local> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(|| Utc::now().with_timezone(&Local))
}

/// "2:34 AM". The container's `TZ` sets the zone.
pub fn clock_time(ms: Millis) -> String {
    local(ms).format("%-I:%M %p").to_string()
}

/// "2:34:05 AM".
pub fn clock_time_seconds(ms: Millis) -> String {
    local(ms).format("%-I:%M:%S %p").to_string()
}

/// "Sat Nov 2, 2:34 AM".
pub fn date_time(ms: Millis) -> String {
    local(ms).format("%a %b %-d, %-I:%M %p").to_string()
}

/// "4 h 40 min", "6 min", "45 s".
pub fn human_duration(ms: Millis) -> String {
    let secs = ms.max(0) / 1000;
    let (h, m, s) = (secs / 3600, (secs % 3600) / 60, secs % 60);
    match (h, m) {
        (0, 0) => format!("{s} s"),
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_durations() {
        assert_eq!(human_duration(4 * 60 * MINUTE + 40 * MINUTE), "4 h 40 min");
        assert_eq!(human_duration(6 * MINUTE), "6 min");
        assert_eq!(human_duration(45 * SECOND), "45 s");
    }

    #[test]
    fn times_are_twelve_hour() {
        let t = clock_time(Utc::now().timestamp_millis());
        assert!(t.ends_with(" AM") || t.ends_with(" PM"), "{t}");
    }
}
