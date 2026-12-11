//! The maintenance form (V46): what it covers (some services, or everything),
//! when it starts (now, or later) and how long it lasts. People think in
//! "from now, for 2 hours", so there are no end dates to type.

use super::form_values;
use crate::db::{Service, Window, WindowFields};
use crate::time::{input_value, parse_input, Millis, DAY, HOUR, MINUTE};

/// The form as typed, so it can be shown again with an error.
#[derive(Debug, Clone)]
pub struct Form {
    pub everything: bool,
    pub picked: Vec<i64>,
    /// "now" or "later".
    pub starts: String,
    pub start_at: String,
    pub length: String,
    /// "min", "h" or "d".
    pub unit: String,
    pub description: String,
}

impl Form {
    pub fn blank(service: Option<i64>, now: Millis) -> Form {
        Form {
            everything: false,
            picked: service.into_iter().collect(),
            starts: "now".into(),
            start_at: input_value(now + HOUR),
            length: "1".into(),
            unit: "h".into(),
            description: String::new(),
        }
    }

    /// The form for an existing window.
    pub fn of(w: &Window, services: Vec<i64>, now: Millis) -> Form {
        let len = w.end_at - w.start_at;
        let (length, unit) = if len % DAY == 0 {
            (len / DAY, "d")
        } else if len % HOUR == 0 {
            (len / HOUR, "h")
        } else {
            ((len + MINUTE - 1) / MINUTE, "min")
        };
        Form {
            everything: w.all_services,
            picked: services,
            starts: if w.start_at <= now { "now" } else { "later" }.into(),
            start_at: input_value(w.start_at),
            length: length.to_string(),
            unit: unit.into(),
            description: w.description.clone(),
        }
    }

    pub fn read(body: &[u8]) -> Form {
        let one = |k: &str| form_values(body, k).pop().unwrap_or_default();
        let services = form_values(body, "service");
        Form {
            everything: services.iter().any(|s| s == "all"),
            picked: services.iter().filter_map(|x| x.parse().ok()).collect(),
            starts: one("starts"),
            start_at: one("start_at"),
            length: one("length"),
            unit: one("unit"),
            description: one("description").trim().chars().take(200).collect(),
        }
    }

    /// Checks the form. `started` is the start of a window that has already
    /// begun: its start can't move, only how long it lasts.
    pub fn check(&self, now: Millis, started: Option<Millis>) -> Result<WindowFields, String> {
        if !self.everything && self.picked.is_empty() {
            return Err("Pick the services it covers, or Everything.".into());
        }
        let start = match (started, self.starts.as_str()) {
            (Some(s), _) => s,
            (None, "later") => parse_input(&self.start_at)
                .filter(|t| *t > now)
                .ok_or("Pick a start time that's still to come, or start it now.")?,
            _ => now,
        };
        let unit = match self.unit.as_str() {
            "min" => MINUTE,
            "d" => DAY,
            _ => HOUR,
        };
        let length = self
            .length
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|n| *n > 0)
            .map(|n| n * unit)
            .filter(|l| *l <= 30 * DAY)
            .ok_or("It lasts at least a minute and at most 30 days.")?;
        if start + length <= now {
            return Err("That would already be over. Make it longer.".into());
        }
        Ok(WindowFields {
            description: self.description.clone(),
            start,
            end: start + length,
            everything: self.everything,
            services: self.picked.clone(),
        })
    }

    pub fn has(&self, s: &Service) -> bool {
        !self.everything && self.picked.contains(&s.id)
    }
    pub fn unit_is(&self, u: &str) -> bool {
        self.unit == u
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(starts: &str, length: &str, unit: &str) -> Form {
        Form {
            everything: true,
            picked: vec![],
            starts: starts.into(),
            start_at: String::new(),
            length: length.into(),
            unit: unit.into(),
            description: String::new(),
        }
    }

    #[test]
    fn now_for_two_hours() {
        let f = form("now", "2", "h").check(1_000_000, None).unwrap();
        assert_eq!((f.start, f.end), (1_000_000, 1_000_000 + 2 * HOUR));
        assert!(f.everything);
    }

    #[test]
    fn a_window_that_started_keeps_its_start() {
        let f = form("later", "90", "min")
            .check(5 * HOUR, Some(4 * HOUR))
            .unwrap();
        assert_eq!((f.start, f.end), (4 * HOUR, 5 * HOUR + 30 * MINUTE));
        assert!(form("now", "30", "min")
            .check(5 * HOUR, Some(4 * HOUR))
            .is_err());
    }

    #[test]
    fn it_needs_something_to_cover() {
        let mut f = form("now", "1", "h");
        f.everything = false;
        assert!(f.check(0, None).is_err());
        f.picked = vec![3];
        assert!(f.check(0, None).is_ok());
        assert!(form("now", "0", "h").check(0, None).is_err());
    }
}
