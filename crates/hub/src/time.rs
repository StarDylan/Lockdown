//! Clock and 12-hour time formatting (D32).

use chrono::{DateTime, Local, TimeZone, Utc};
#[cfg(test)]
use std::sync::atomic::{AtomicI64, Ordering};

/// Unix milliseconds.
pub type Millis = i64;

pub const SECOND: Millis = 1_000;
pub const MINUTE: Millis = 60 * SECOND;
pub const HOUR: Millis = 60 * MINUTE;
pub const DAY: Millis = 24 * HOUR;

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

/// "Dec 10, 9:41 PM".
pub fn date_time(ms: Millis) -> String {
    local(ms).format("%b %-d, %-I:%M %p").to_string()
}

/// A `datetime-local` input's value, in the hub's zone.
pub fn input_value(ms: Millis) -> String {
    local(ms).format("%Y-%m-%dT%H:%M").to_string()
}

/// Reads a `datetime-local` input's value, in the hub's zone.
pub fn parse_input(s: &str) -> Option<Millis> {
    let t = chrono::NaiveDateTime::parse_from_str(s.trim(), "%Y-%m-%dT%H:%M").ok()?;
    Some(Local.from_local_datetime(&t).earliest()?.timestamp_millis())
}

/// "just now", "14 min ago", "2 h ago", "3 d ago".
pub fn ago(ms: Millis, now: Millis) -> String {
    let d = (now - ms).max(0);
    if d < MINUTE {
        "just now".into()
    } else if d < HOUR {
        format!("{} min ago", d / MINUTE)
    } else if d < DAY {
        format!("{} h ago", d / HOUR)
    } else {
        format!("{} d ago", d / DAY)
    }
}

/// A length of time for people: "45 min", "2 h", "2 h 30 min", "3 d".
pub fn span(d: Millis) -> String {
    let d = d.max(0);
    let (h, m) = (d / HOUR, (d % HOUR) / MINUTE);
    if d < MINUTE {
        "under a minute".into()
    } else if d < HOUR {
        format!("{m} min")
    } else if d >= 2 * DAY && d % DAY == 0 || d >= 3 * DAY {
        format!("{} d", (d + DAY / 2) / DAY)
    } else if m == 0 {
        format!("{h} h")
    } else {
        format!("{h} h {m} min")
    }
}

/// "in 2 h" or "2 h ago", from now.
pub fn relative(ms: Millis, now: Millis) -> String {
    if ms >= now {
        format!("in {}", span(ms - now))
    } else {
        format!("{} ago", span(now - ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_read_naturally() {
        assert_eq!(span(45 * MINUTE), "45 min");
        assert_eq!(span(2 * HOUR), "2 h");
        assert_eq!(span(2 * HOUR + 30 * MINUTE), "2 h 30 min");
        assert_eq!(span(2 * DAY), "2 d");
        assert_eq!(relative(10 * HOUR, 8 * HOUR), "in 2 h");
        assert_eq!(relative(8 * HOUR, 8 * HOUR + 35 * MINUTE), "35 min ago");
    }

    #[test]
    fn ago_rounds_down() {
        assert_eq!(ago(0, 30 * SECOND), "just now");
        assert_eq!(ago(0, 14 * MINUTE + 59 * SECOND), "14 min ago");
        assert_eq!(ago(0, 2 * HOUR), "2 h ago");
        assert_eq!(ago(0, 3 * DAY), "3 d ago");
    }

    #[test]
    fn inputs_round_trip_to_the_minute() {
        let now = 1_765_000_000_000 - 1_765_000_000_000 % MINUTE;
        assert_eq!(parse_input(&input_value(now)), Some(now));
        assert_eq!(parse_input("soon"), None);
    }

    #[test]
    fn times_are_twelve_hour() {
        let t = clock_time(Utc::now().timestamp_millis());
        assert!(t.ends_with(" AM") || t.ends_with(" PM"), "{t}");
        let t = date_time(Utc::now().timestamp_millis());
        assert!(t.ends_with(" AM") || t.ends_with(" PM"), "{t}");
    }
}
