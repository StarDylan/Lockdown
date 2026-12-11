//! Times as people see them: 12-hour AM/PM everywhere (D32).

use chrono::{Local, TimeZone};
use lockdown_protocol::AgentIncident;

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// "5:31 PM", in this computer's time zone.
pub fn clock(ms: i64) -> String {
    match Local.timestamp_millis_opt(ms).single() {
        Some(t) => t.format("%-I:%M %p").to_string(),
        None => String::new(),
    }
}

/// "6 min", "1 h 5 min", "just now".
pub fn duration(from_ms: i64, now_ms: i64) -> String {
    let mins = (now_ms - from_ms).max(0) / 60_000;
    match mins {
        0 => "just now".into(),
        m if m < 60 => format!("{m} min"),
        m if m % 60 == 0 => format!("{} h", m / 60),
        m => format!("{} h {} min", m / 60, m % 60),
    }
}

/// "Emergency · Appliances · #1041 · 5:31 PM".
pub fn detail(i: &AgentIncident) -> String {
    format!("{} · {}", i.heading(), clock(i.created_at))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration(0, 30_000), "just now");
        assert_eq!(duration(0, 6 * 60_000), "6 min");
        assert_eq!(duration(0, 65 * 60_000), "1 h 5 min");
        assert_eq!(duration(0, 120 * 60_000), "2 h");
        assert_eq!(duration(10, 0), "just now");
    }

    #[test]
    fn clock_is_twelve_hour() {
        let t = clock(now_ms());
        assert!(t.ends_with(" AM") || t.ends_with(" PM"), "{t}");
        assert!(!t.starts_with('0'), "{t}");
    }
}
