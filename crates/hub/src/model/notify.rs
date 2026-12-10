//! Contact-method kinds and styles, presence conditions, and the editable
//! severity mapping (notifications.md, model.md).

use super::{Priority, Severity, Urgency};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MethodKind {
    Desktop,
    Push,
    Notify,
    Script,
}

impl MethodKind {
    pub const ALL: [MethodKind; 4] = [
        MethodKind::Desktop,
        MethodKind::Push,
        MethodKind::Notify,
        MethodKind::Script,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            MethodKind::Desktop => "desktop",
            MethodKind::Push => "push",
            MethodKind::Notify => "notify",
            MethodKind::Script => "script",
        }
    }
    pub fn parse(s: &str) -> Option<MethodKind> {
        Self::ALL.into_iter().find(|k| k.as_str() == s.trim())
    }
    pub fn label(self) -> &'static str {
        match self {
            MethodKind::Desktop => "Desktop",
            MethodKind::Push => "Push",
            MethodKind::Notify => "Notify",
            MethodKind::Script => "HA script",
        }
    }
    /// "every desktop", for rules that name a kind rather than one method.
    pub fn every(self) -> &'static str {
        match self {
            MethodKind::Desktop => "Every desktop",
            MethodKind::Push => "Every phone",
            MethodKind::Notify => "Every notify service",
            MethodKind::Script => "Every script",
        }
    }
    /// The styles this kind can be sent in, first is the default: (value, label).
    pub fn styles(self) -> &'static [(&'static str, &'static str)] {
        match self {
            MethodKind::Desktop => &[
                ("takeover", "CODE RED takeover"),
                ("popup", "popup"),
                ("banner", "banner"),
            ],
            MethodKind::Push => &[
                ("critical", "critical push"),
                ("time_sensitive", "time-sensitive push"),
                ("quiet", "quiet push"),
            ],
            MethodKind::Notify => &[("message", "message")],
            MethodKind::Script => &[("run", "run")],
        }
    }
    pub fn style_label(self, style: &str) -> &'static str {
        self.styles()
            .iter()
            .find(|(v, _)| *v == style)
            .or(self.styles().first())
            .map(|(_, l)| *l)
            .unwrap_or("")
    }
    pub fn has_style(self, style: &str) -> bool {
        self.styles().iter().any(|(v, _)| *v == style)
    }
}

/// A presence signal a rule can depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub enum Signal {
    Home,
    Awake,
    AtComputer,
    InMeeting,
}

impl Signal {
    pub const ALL: [Signal; 4] = [
        Signal::Home,
        Signal::Awake,
        Signal::AtComputer,
        Signal::InMeeting,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Signal::Home => "home",
            Signal::Awake => "awake",
            Signal::AtComputer => "at_computer",
            Signal::InMeeting => "in_meeting",
        }
    }
    pub fn parse(s: &str) -> Option<Signal> {
        Self::ALL.into_iter().find(|x| x.as_str() == s.trim())
    }
    /// How the condition reads: "home" / "away", "at a computer" / "not at a computer".
    pub fn phrase(self, want: bool) -> &'static str {
        match (self, want) {
            (Signal::Home, true) => "home",
            (Signal::Home, false) => "away",
            (Signal::Awake, true) => "awake",
            (Signal::Awake, false) => "asleep",
            (Signal::AtComputer, true) => "at a computer",
            (Signal::AtComputer, false) => "not at a computer",
            (Signal::InMeeting, true) => "in a meeting",
            (Signal::InMeeting, false) => "not in a meeting",
        }
    }
}

/// "Only if" on a rule: the signal must be `want`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Condition {
    pub signal: Signal,
    pub want: bool,
}

impl Condition {
    /// "home,!at_computer" → [home, not at a computer]. Unknown words are dropped.
    pub fn parse_list(s: &str) -> Vec<Condition> {
        s.split(',')
            .filter_map(|w| {
                let w = w.trim();
                let (want, name) = match w.strip_prefix('!') {
                    Some(n) => (false, n),
                    None => (true, w),
                };
                Signal::parse(name).map(|signal| Condition { signal, want })
            })
            .collect()
    }
    pub fn format_list(cs: &[Condition]) -> String {
        cs.iter().map(|c| c.token()).collect::<Vec<_>>().join(",")
    }
    /// "home" or "!home", as stored and as form values.
    pub fn token(&self) -> String {
        let bang = if self.want { "" } else { "!" };
        format!("{bang}{}", self.signal.as_str())
    }
    pub fn phrase(&self) -> &'static str {
        self.signal.phrase(self.want)
    }
}

/// One row of a service's severity mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mapped {
    pub urgency: Urgency,
    pub priority: Option<Priority>,
}

impl Mapped {
    /// The priority as 1 to 5, or 0 for none, for the form.
    pub fn priority_n(&self) -> i64 {
        self.priority.map_or(0, |p| i64::from(p.0))
    }
}

/// Severity → urgency and priority, in the order critical, error, warning, info.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeverityMap(pub [Mapped; 4]);

pub const SEVERITIES: [Severity; 4] = [
    Severity::Critical,
    Severity::Error,
    Severity::Warning,
    Severity::Info,
];

impl Default for SeverityMap {
    fn default() -> Self {
        SeverityMap(SEVERITIES.map(|s| {
            let (urgency, p) = s.mapping();
            Mapped {
                urgency,
                priority: Some(p),
            }
        }))
    }
}

impl SeverityMap {
    /// The stored JSON; empty or unreadable means the defaults.
    pub fn from_db(s: &str) -> SeverityMap {
        serde_json::from_str(s).unwrap_or_default()
    }
    /// Empty when it's the defaults, so changing the defaults later reaches them.
    pub fn to_db(self) -> String {
        if self == SeverityMap::default() {
            String::new()
        } else {
            serde_json::to_string(&self).unwrap_or_default()
        }
    }
    pub fn get(&self, s: Severity) -> Mapped {
        let i = SEVERITIES.iter().position(|x| *x == s).unwrap_or(0);
        self.0[i]
    }
    /// Rows for the page: (severity, mapping).
    pub fn rows(&self) -> Vec<(&'static str, Mapped)> {
        SEVERITIES
            .iter()
            .zip(self.0)
            .map(|(s, m)| (s.as_str(), m))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conditions_round_trip() {
        let cs = Condition::parse_list("home, !at_computer,bogus");
        assert_eq!(cs.len(), 2);
        assert_eq!(cs[1].phrase(), "not at a computer");
        assert_eq!(Condition::format_list(&cs), "home,!at_computer");
    }

    #[test]
    fn the_default_mapping_is_stored_as_empty() {
        let mut m = SeverityMap::default();
        assert_eq!(m.to_db(), "");
        m.0[2].urgency = Urgency::High;
        let back = SeverityMap::from_db(&m.to_db());
        assert_eq!(back.get(Severity::Warning).urgency, Urgency::High);
        assert_eq!(SeverityMap::from_db("junk"), SeverityMap::default());
    }
}
