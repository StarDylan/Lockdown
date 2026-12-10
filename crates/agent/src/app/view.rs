//! What goes on screen for which incident (`docs/v2/clients.md`). The hub's
//! `notify` picks the style (the person's notification rule did); these
//! pure functions decide what stays, so they're tested without windows.

use crate::fmt;
use lockdown_protocol::{AgentIncident, Colour, IncidentStatus, Style};
use std::collections::{HashMap, HashSet};

/// An alert the hub sent to this computer, until it's closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alerted {
    pub incident: AgentIncident,
    pub style: Style,
    pub sound: bool,
}

/// An alert stays while its incident is listed as triggered. Acknowledged
/// (by anyone) or resolved closes it, as the hub's `close` does.
pub fn alert_stays(number: i64, list: &[AgentIncident]) -> bool {
    list.iter()
        .any(|i| i.number == number && i.status == IncidentStatus::Triggered)
}

/// The latest copy of an alerted incident: from the list if it's there.
pub fn current<'a>(a: &'a Alerted, list: &'a [AgentIncident]) -> &'a AgentIncident {
    list.iter()
        .find(|i| i.number == a.incident.number)
        .unwrap_or(&a.incident)
}

/// The alerts of one style, worst first.
pub fn with_style(alerts: &HashMap<i64, Alerted>, style: Style) -> Vec<&Alerted> {
    let mut v: Vec<&Alerted> = alerts.values().filter(|a| a.style == style).collect();
    v.sort_by_key(|a| a.incident.rank());
    v
}

/// The incidents the frame is for (shown as a takeover here, closed, and
/// still open), worst first, and the frame's colour.
pub fn framed<'a>(
    list: &'a [AgentIncident],
    framed: &HashSet<i64>,
) -> (Option<Colour>, Vec<&'a AgentIncident>) {
    let mut v: Vec<&AgentIncident> = list
        .iter()
        .filter(|i| framed.contains(&i.number) && i.status != IncidentStatus::Resolved)
        .collect();
    v.sort_by_key(|i| i.rank());
    (v.first().map(|i| i.colour()), v)
}

/// "P1 · Appliances · #1041 · Smoke in the kitchen · acknowledged · active 6 min · +1 more".
pub fn bar_text(list: &[&AgentIncident], now_ms: i64) -> String {
    let Some(i) = list.first() else {
        return String::new();
    };
    let mut t = format!("{} · {}", i.heading(), i.title);
    if i.drill {
        t = format!("DRILL · {t}");
    }
    if i.acked_by_me {
        t.push_str(" · acknowledged by you");
    } else if i.status == IncidentStatus::Acknowledged {
        t.push_str(" · acknowledged");
    }
    t.push_str(&format!(
        " · active {}",
        fmt::duration(i.created_at, now_ms)
    ));
    if list.len() > 1 {
        t.push_str(&format!(" · +{} more", list.len() - 1));
    }
    t
}

/// The pill's text when the macOS bar is collapsed: "#1041 · 2".
pub fn pill_text(list: &[&AgentIncident]) -> String {
    match list.first() {
        Some(i) => format!("#{} · {}", i.number, list.len()),
        None => String::new(),
    }
}

/// The worst colour among open incidents, for the tray icon.
pub fn worst(list: &[AgentIncident]) -> Option<Colour> {
    list.iter()
        .filter(|i| i.status != IncidentStatus::Resolved)
        .map(|i| i.colour())
        .max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lockdown_protocol::{Priority, Urgency};

    pub fn incident(number: i64, status: IncidentStatus, p: u8) -> AgentIncident {
        AgentIncident {
            number,
            title: "Smoke in the kitchen".into(),
            service: "Home".into(),
            status,
            urgency: Urgency::High,
            priority: Priority::new(p),
            drill: false,
            acked_by_me: false,
            created_at: 0,
        }
    }

    #[test]
    fn alerts_stay_while_triggered() {
        let list = vec![
            incident(1, IncidentStatus::Triggered, 1),
            incident(2, IncidentStatus::Acknowledged, 1),
        ];
        assert!(alert_stays(1, &list));
        assert!(!alert_stays(2, &list), "acknowledged by anyone closes it");
        assert!(!alert_stays(3, &list), "resolved: gone from the list");
    }

    #[test]
    fn alerts_are_grouped_by_style_worst_first() {
        let alert = |n, p, style| Alerted {
            incident: incident(n, IncidentStatus::Triggered, p),
            style,
            sound: false,
        };
        let alerts: HashMap<i64, Alerted> = [
            (1, alert(1, 3, Style::Popup)),
            (2, alert(2, 1, Style::Popup)),
            (3, alert(3, 1, Style::Banner)),
        ]
        .into();
        let popups = with_style(&alerts, Style::Popup);
        assert_eq!(
            popups.iter().map(|a| a.incident.number).collect::<Vec<_>>(),
            [2, 1]
        );
        assert!(with_style(&alerts, Style::Takeover).is_empty());
    }

    #[test]
    fn a_closed_takeover_leaves_the_frame_until_resolved() {
        let mut acked = incident(7, IncidentStatus::Acknowledged, 1);
        acked.acked_by_me = true;
        let orange = incident(8, IncidentStatus::Acknowledged, 3);
        let list = vec![orange, acked];
        let set: HashSet<i64> = [7, 8, 9].into();
        let (colour, v) = framed(&list, &set);
        assert_eq!(colour, Some(Colour::Red));
        assert_eq!(v[0].number, 7);
        let t = bar_text(&v, 6 * 60_000);
        assert_eq!(
            t,
            "P1 · Home · #7 · Smoke in the kitchen · acknowledged by you · active 6 min · +1 more"
        );
        assert_eq!(pill_text(&v), "#7 · 2");
        assert_eq!(framed(&[], &set).0, None);
        assert_eq!(worst(&list), Some(Colour::Red));
    }
}
