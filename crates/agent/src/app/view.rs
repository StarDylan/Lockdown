//! What goes on screen for which alarm (`routing.md` § Levels, D31, P10).
//! Pure functions, so the rules can be tested without windows.

use crate::fmt;
use crate::settings::Settings;
use lockdown_protocol::{AgentAlarm, AlarmState, Level};

/// The alert an `alert` message from the hub opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Alert {
    None,
    Toast,
    Popup,
    Takeover,
}

pub fn alert_for(a: &AgentAlarm, s: &Settings) -> Alert {
    if a.acked_by_me || a.state == AlarmState::Resolved {
        return Alert::None;
    }
    match a.level {
        Level::Info => Alert::None,
        Level::Notice if s.toast_level2 => Alert::Toast,
        Level::Warning if s.toast_level3 => Alert::Toast,
        Level::Notice | Level::Warning => Alert::None,
        Level::Critical => Alert::Popup,
        Level::Emergency => Alert::Takeover,
    }
}

/// Whether a popup or takeover already open for this alarm should stay:
/// until this person acks it or it resolves (D18: takeovers close per
/// person). `alarm` is `None` once it has dropped out of the list.
pub fn alert_stays(alarm: Option<&AgentAlarm>) -> bool {
    alarm.is_some_and(|a| !a.acked_by_me && a.state != AlarmState::Resolved)
}

/// CODE RED opens for any Level 5 alarm this person hasn't acked, straight
/// from the list (safety rule 1: Level 5 reaches every device), unless
/// `depends` holds it. Lower levels wait for the hub's `alert`.
pub fn takes_over(a: &AgentAlarm) -> bool {
    a.level == Level::Emergency && !a.held && alert_stays(Some(a))
}

/// What stays after this person's ack, until the alarm resolves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Frame {
    None,
    Amber,
    Red,
}

pub fn frame_for(a: &AgentAlarm, s: &Settings) -> Frame {
    if !a.acked_by_me || a.state == AlarmState::Resolved {
        return Frame::None;
    }
    match a.level {
        Level::Emergency => Frame::Red,
        Level::Critical if s.frame_level4 => Frame::Amber,
        _ => Frame::None,
    }
}

/// The alarms the frame is for, most severe and then oldest first, and
/// the frame's color.
pub fn framed<'a>(alarms: &'a [AgentAlarm], s: &Settings) -> (Frame, Vec<&'a AgentAlarm>) {
    let mut list: Vec<_> = alarms
        .iter()
        .filter(|a| frame_for(a, s) != Frame::None)
        .collect();
    list.sort_by_key(|a| (std::cmp::Reverse(a.level), a.fired_at));
    let top = list.first().map_or(Frame::None, |a| frame_for(a, s));
    (top, list)
}

/// "CODE RED · Smoke in the kitchen · acked by you 5:31 PM · active 6 min".
pub fn bar_text(list: &[&AgentAlarm], now_ms: i64) -> String {
    let Some(a) = list.first() else {
        return String::new();
    };
    let head = if a.level == Level::Emergency {
        "CODE RED".to_string()
    } else {
        format!("LEVEL {}", a.level.number())
    };
    let mut t = format!("{head} · {}", a.title);
    if a.is_drill {
        t = format!("DRILL · {t}");
    }
    if let Some(at) = a.my_ack_at {
        t.push_str(&format!(" · acked by you {}", fmt::clock(at)));
    }
    t.push_str(&format!(" · active {}", fmt::duration(a.fired_at, now_ms)));
    if list.len() > 1 {
        t.push_str(&format!(" · +{} more", list.len() - 1));
    }
    t
}

/// The pill's text when the macOS bar is collapsed.
pub fn pill_text(list: &[&AgentAlarm]) -> String {
    match list.first() {
        Some(a) if a.level == Level::Emergency => format!("CODE RED · {}", list.len()),
        Some(a) => format!("LEVEL {} · {}", a.level.number(), list.len()),
        None => String::new(),
    }
}

/// The highest level among active alarms, for the tray icon's color.
pub fn highest(alarms: &[AgentAlarm]) -> Option<Level> {
    alarms
        .iter()
        .filter(|a| a.state != AlarmState::Resolved)
        .map(|a| a.level)
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alarm(level: Level, acked: bool) -> AgentAlarm {
        AgentAlarm {
            id: level.number() as i64,
            title: "Smoke in the kitchen".into(),
            level,
            state: if acked {
                AlarmState::Acknowledged
            } else {
                AlarmState::Triggered
            },
            is_drill: false,
            acked_by_me: acked,
            my_ack_at: acked.then_some(0),
            held: false,
            fired_at: 0,
        }
    }

    #[test]
    fn each_level_gets_its_alert() {
        let s = Settings::default();
        assert_eq!(alert_for(&alarm(Level::Info, false), &s), Alert::None);
        assert_eq!(alert_for(&alarm(Level::Notice, false), &s), Alert::Toast);
        assert_eq!(alert_for(&alarm(Level::Warning, false), &s), Alert::Toast);
        assert_eq!(alert_for(&alarm(Level::Critical, false), &s), Alert::Popup);
        assert_eq!(
            alert_for(&alarm(Level::Emergency, false), &s),
            Alert::Takeover
        );
        assert_eq!(alert_for(&alarm(Level::Emergency, true), &s), Alert::None);
    }

    #[test]
    fn toasts_can_be_turned_off_but_not_popups_or_code_red() {
        let s = Settings {
            toast_level2: false,
            toast_level3: false,
            frame_level4: false,
            ..Settings::default()
        };
        assert_eq!(alert_for(&alarm(Level::Notice, false), &s), Alert::None);
        assert_eq!(alert_for(&alarm(Level::Critical, false), &s), Alert::Popup);
        assert_eq!(
            alert_for(&alarm(Level::Emergency, false), &s),
            Alert::Takeover
        );
        assert_eq!(frame_for(&alarm(Level::Critical, true), &s), Frame::None);
        // D31 is Dylan's: the red frame can't be turned off.
        assert_eq!(frame_for(&alarm(Level::Emergency, true), &s), Frame::Red);
    }

    #[test]
    fn someone_elses_ack_keeps_my_takeover() {
        let mut a = alarm(Level::Emergency, false);
        a.state = AlarmState::Acknowledged;
        assert!(alert_stays(Some(&a)));
        a.acked_by_me = true;
        assert!(!alert_stays(Some(&a)));
        assert!(!alert_stays(None));
    }

    #[test]
    fn code_red_opens_from_the_list_unless_held() {
        let mut a = alarm(Level::Emergency, false);
        assert!(takes_over(&a));
        a.held = true;
        assert!(!takes_over(&a));
        assert!(!takes_over(&alarm(Level::Critical, false)));
        assert!(!takes_over(&alarm(Level::Emergency, true)));
    }

    #[test]
    fn frame_follows_the_most_severe_acked_alarm() {
        let s = Settings::default();
        let list = vec![alarm(Level::Critical, true), alarm(Level::Emergency, true)];
        let (f, framed) = framed(&list, &s);
        assert_eq!(f, Frame::Red);
        assert_eq!(framed[0].level, Level::Emergency);
        let t = bar_text(&framed, 6 * 60_000);
        assert!(
            t.starts_with("CODE RED · Smoke in the kitchen · acked by you "),
            "{t}"
        );
        assert!(t.ends_with(" · active 6 min · +1 more"), "{t}");
        assert_eq!(pill_text(&framed), "CODE RED · 2");
        assert_eq!(highest(&list), Some(Level::Emergency));
    }
}
