//! Quiet hours (P22): Grafana's time intervals ("mute timings"), read from
//! `/api/v1/provisioning/mute-timings`, and the check the engine runs
//! before a hub-run step, repeat or Follow delivery.
//!
//! A step is quiet while one of its policy's mute timings is in effect, or
//! while its policy has active timings and none of them is. Level 5 is
//! never quiet (safety rule 1); the engine checks that, not this module.
//!
//! The fields follow Alertmanager's time intervals: every field that is
//! set must match, and an empty field matches anything. Times are
//! `HH:MM`, start inclusive and end exclusive; a range that ends before it
//! starts (`22:00`–`07:00`) runs overnight.

use crate::time::{Millis, MINUTE};
use chrono::{Datelike, NaiveDate, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde_json::Value;
use std::collections::HashMap;

/// The furthest ahead the hub looks for the end of quiet hours. A timing
/// that never ends is checked again after this long.
pub const LOOK_AHEAD: Millis = 8 * 24 * 60 * MINUTE;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TimeInterval {
    /// Minutes of the day, `[start, end)`.
    pub times: Vec<(u32, u32)>,
    /// 0 = Sunday.
    pub weekdays: Vec<(u32, u32)>,
    /// Negative counts back from the end of the month (-1 is the last day).
    pub days_of_month: Vec<(i32, i32)>,
    pub months: Vec<(u32, u32)>,
    pub years: Vec<(i32, i32)>,
    pub location: Option<Tz>,
}

/// Named timings: each name has one or more intervals.
pub type Timings = HashMap<String, Vec<TimeInterval>>;

/// A step's quiet hours, from its notification policy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepQuiet {
    pub mute: Vec<String>,
    pub active: Vec<String>,
}

impl StepQuiet {
    pub fn is_empty(&self) -> bool {
        self.mute.is_empty() && self.active.is_empty()
    }

    /// Unknown names are ignored, so a deleted timing never silences a step.
    pub fn quiet_at(&self, timings: &Timings, at: Millis) -> bool {
        let on = |name: &String| {
            timings
                .get(name)
                .is_some_and(|ivs| ivs.iter().any(|iv| iv.contains(at)))
        };
        let known_active: Vec<&String> = self
            .active
            .iter()
            .filter(|n| timings.contains_key(*n))
            .collect();
        self.mute.iter().any(on) || (!known_active.is_empty() && !known_active.into_iter().any(on))
    }

    /// If the step is quiet at `now`, when it next isn't (to the minute).
    pub fn quiet_until(&self, timings: &Timings, now: Millis) -> Option<Millis> {
        if self.is_empty() || !self.quiet_at(timings, now) {
            return None;
        }
        let mut t = (now / MINUTE + 1) * MINUTE;
        while t < now + LOOK_AHEAD {
            if !self.quiet_at(timings, t) {
                return Some(t);
            }
            t += MINUTE;
        }
        Some(now + LOOK_AHEAD)
    }
}

impl TimeInterval {
    pub fn contains(&self, at: Millis) -> bool {
        let Some(utc) = Utc.timestamp_millis_opt(at).single() else {
            return false;
        };
        let t = utc.with_timezone(&self.location.unwrap_or(Tz::UTC));
        let minute = t.hour() * 60 + t.minute();
        let in_range = |ranges: &[(u32, u32)], v: u32| {
            ranges.is_empty() || ranges.iter().any(|&(a, b)| a <= v && v <= b)
        };
        let times_ok = self.times.is_empty()
            || self.times.iter().any(|&(s, e)| {
                if s <= e {
                    s <= minute && minute < e
                } else {
                    minute >= s || minute < e
                }
            });
        let last = days_in_month(t.year(), t.month()) as i32;
        let dom = |d: i32| if d < 0 { last + d + 1 } else { d };
        let day = t.day() as i32;
        let dom_ok = self.days_of_month.is_empty()
            || self
                .days_of_month
                .iter()
                .any(|&(a, b)| dom(a) <= day && day <= dom(b));
        let years_ok = self.years.is_empty()
            || self
                .years
                .iter()
                .any(|&(a, b)| a <= t.year() && t.year() <= b);
        times_ok
            && in_range(&self.weekdays, t.weekday().num_days_from_sunday())
            && dom_ok
            && in_range(&self.months, t.month())
            && years_ok
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let (y, m) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    NaiveDate::from_ymd_opt(y, m, 1)
        .and_then(|d| d.pred_opt())
        .map(|d| d.day())
        .unwrap_or(31)
}

fn hhmm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h <= 24 && m < 60 && h * 60 + m <= 24 * 60).then_some(h * 60 + m)
}

const WEEKDAYS: [&str; 7] = [
    "sunday",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
];
const MONTHS: [&str; 12] = [
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Parses `"a"` or `"a:b"` with a parser for one end.
fn ranges<T: Copy>(v: Option<&Value>, one: impl Fn(&str) -> Option<T>) -> Vec<(T, T)> {
    v.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let s = r.as_str()?.trim().to_ascii_lowercase();
            // Negative days of the month: "-3:-1".
            match s.char_indices().skip(1).find(|&(_, c)| c == ':') {
                Some((i, _)) => Some((one(&s[..i])?, one(&s[i + 1..])?)),
                None => one(&s).map(|x| (x, x)),
            }
        })
        .collect()
}

fn named(names: &'static [&'static str], base: u32) -> impl Fn(&str) -> Option<u32> {
    move |s: &str| {
        names
            .iter()
            .position(|n| *n == s)
            .map(|i| i as u32 + base)
            .or_else(|| s.parse().ok())
    }
}

fn parse_interval(v: &Value) -> TimeInterval {
    let times = v
        .get("times")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|t| {
            Some((
                hhmm(t.get("start_time")?.as_str()?)?,
                hhmm(t.get("end_time")?.as_str()?)?,
            ))
        })
        .collect();
    TimeInterval {
        times,
        weekdays: ranges(v.get("weekdays"), named(&WEEKDAYS, 0)),
        days_of_month: ranges(v.get("days_of_month"), |s| s.parse().ok()),
        months: ranges(v.get("months"), named(&MONTHS, 1)),
        years: ranges(v.get("years"), |s| s.parse().ok()),
        location: v
            .get("location")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .and_then(|s| s.parse().ok()),
    }
}

/// Reads Grafana's list of mute timings.
pub fn parse_timings(list: &Value) -> Timings {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let name = t.get("name")?.as_str()?.to_string();
            let ivs = t
                .get("time_intervals")
                .and_then(Value::as_array)
                .map(|a| a.iter().map(parse_interval).collect())
                .unwrap_or_default();
            Some((name, ivs))
        })
        .collect()
}

#[cfg(test)]
mod tests;
