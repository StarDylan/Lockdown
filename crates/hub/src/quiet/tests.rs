use super::*;
use serde_json::json;

/// Unix millis for a UTC date and time.
fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> Millis {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0)
        .unwrap()
        .timestamp_millis()
}

fn timings() -> Timings {
    parse_timings(&json!([
        {
            "name": "nights",
            "time_intervals": [{ "times": [{ "start_time": "22:00", "end_time": "07:00" }] }]
        },
        {
            "name": "weekday evenings LA",
            "time_intervals": [{
                "times": [{ "start_time": "18:00", "end_time": "24:00" }],
                "weekdays": ["monday:friday"],
                "location": "America/Los_Angeles"
            }]
        },
        {
            "name": "last day",
            "time_intervals": [{ "days_of_month": ["-1"], "months": ["february", "12"] }]
        },
        {
            "name": "office",
            "time_intervals": [{ "times": [{ "start_time": "09:00", "end_time": "17:00" }] }]
        }
    ]))
}

fn mute(names: &[&str]) -> StepQuiet {
    StepQuiet {
        mute: names.iter().map(|s| s.to_string()).collect(),
        active: vec![],
    }
}

#[test]
fn overnight_ranges_wrap() {
    let t = timings();
    let q = mute(&["nights"]);
    // Mon Nov 2, 2026.
    assert!(q.quiet_at(&t, at(2026, 11, 2, 23, 30)));
    assert!(q.quiet_at(&t, at(2026, 11, 3, 6, 59)));
    assert!(!q.quiet_at(&t, at(2026, 11, 3, 7, 0)));
    assert!(!q.quiet_at(&t, at(2026, 11, 2, 21, 59)));
}

#[test]
fn quiet_until_finds_the_end() {
    let t = timings();
    let q = mute(&["nights"]);
    assert_eq!(
        q.quiet_until(&t, at(2026, 11, 2, 23, 30) + 12_345),
        Some(at(2026, 11, 3, 7, 0))
    );
    assert_eq!(q.quiet_until(&t, at(2026, 11, 2, 12, 0)), None);
}

#[test]
fn weekdays_and_location() {
    let t = timings();
    let q = mute(&["weekday evenings LA"]);
    // Tue Nov 3, 7:00 PM in Los Angeles (PST) is 03:00 UTC on Wed.
    assert!(q.quiet_at(&t, at(2026, 11, 4, 3, 0)));
    // Sat Nov 7, 7:00 PM in Los Angeles.
    assert!(!q.quiet_at(&t, at(2026, 11, 8, 3, 0)));
    // Tue 5:00 PM in Los Angeles.
    assert!(!q.quiet_at(&t, at(2026, 11, 4, 1, 0)));
}

#[test]
fn days_of_month_count_back_and_months_take_names() {
    let t = timings();
    let q = mute(&["last day"]);
    assert!(q.quiet_at(&t, at(2026, 2, 28, 12, 0)));
    assert!(!q.quiet_at(&t, at(2028, 2, 28, 12, 0)), "leap year");
    assert!(q.quiet_at(&t, at(2028, 2, 29, 12, 0)));
    assert!(q.quiet_at(&t, at(2026, 12, 31, 12, 0)));
    assert!(!q.quiet_at(&t, at(2026, 3, 31, 12, 0)));
}

#[test]
fn active_timings_quiet_everything_outside_them() {
    let t = timings();
    let q = StepQuiet {
        mute: vec![],
        active: vec!["office".into()],
    };
    assert!(!q.quiet_at(&t, at(2026, 11, 2, 10, 0)));
    assert!(q.quiet_at(&t, at(2026, 11, 2, 8, 0)));
    assert_eq!(
        q.quiet_until(&t, at(2026, 11, 2, 8, 0)),
        Some(at(2026, 11, 2, 9, 0))
    );
}

#[test]
fn unknown_names_never_quiet_a_step() {
    let t = timings();
    assert!(!mute(&["deleted"]).quiet_at(&t, at(2026, 11, 2, 23, 0)));
    let q = StepQuiet {
        mute: vec![],
        active: vec!["deleted".into()],
    };
    assert!(!q.quiet_at(&t, at(2026, 11, 2, 3, 0)));
}

#[test]
fn a_timing_that_never_ends_is_rechecked_later() {
    let t = parse_timings(&json!([{ "name": "always", "time_intervals": [{}] }]));
    let now = at(2026, 11, 2, 12, 0);
    assert_eq!(
        mute(&["always"]).quiet_until(&t, now),
        Some(now + LOOK_AHEAD)
    );
}
