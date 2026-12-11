//! Contact-method kinds and styles, and presence conditions (notifications.md).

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
    /// One row per signal for the "Only if" forms: the signal, its two
    /// phrases, and "", "yes" or "no" for what's chosen.
    pub fn rows(cs: &[Condition]) -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
        Signal::ALL
            .iter()
            .map(|sig| {
                let v = match cs.iter().find(|c| c.signal == *sig) {
                    Some(c) if c.want => "yes",
                    Some(_) => "no",
                    None => "",
                };
                (sig.as_str(), sig.phrase(true), sig.phrase(false), v)
            })
            .collect()
    }
}

/// What an unknown presence signal does to a rule or a policy layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum IfUnknown {
    /// Go ahead as if the condition were met, and say so in the timeline.
    #[default]
    Notify,
    /// Hold off until the signal is known, then check again.
    Wait,
}

impl IfUnknown {
    pub fn as_str(self) -> &'static str {
        match self {
            IfUnknown::Notify => "notify",
            IfUnknown::Wait => "wait",
        }
    }
    pub fn parse(s: &str) -> IfUnknown {
        match s.trim() {
            "wait" => IfUnknown::Wait,
            _ => IfUnknown::Notify,
        }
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
}
