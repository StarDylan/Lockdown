//! What goes on screen for which incident (`docs/clients.md`). The hub's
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
/// (by anyone) or resolved closes it, as the hub's `close` does. A
/// Resolved rule's banner is for a resolved incident: it stays until its
/// own time is up (`RESOLVED_FOR`).
pub fn alert_stays(a: &Alerted, list: &[AgentIncident]) -> bool {
    a.incident.status == IncidentStatus::Resolved
        || list
            .iter()
            .any(|i| i.number == a.incident.number && i.status == IncidentStatus::Triggered)
}

/// How long a Resolved rule's green banner stays (V59).
pub const RESOLVED_FOR: std::time::Duration = std::time::Duration::from_secs(60);

/// The latest copy of an alerted incident: from the list if it's there,
/// unless the alert is a Resolved rule's, which already has the last word.
pub fn current<'a>(a: &'a Alerted, list: &'a [AgentIncident]) -> &'a AgentIncident {
    if a.incident.status == IncidentStatus::Resolved {
        return &a.incident;
    }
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

/// "Emergency · Appliances · #1041 · Smoke in the kitchen · acknowledged · active 6 min · +1 more".
pub fn bar_text(list: &[&AgentIncident], now_ms: i64) -> String {
    let Some(i) = list.first() else {
        return String::new();
    };
    let mut t = format!("{} · {}", i.heading(), i.title);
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
    use lockdown_protocol::Urgency;

    pub fn incident(number: i64, status: IncidentStatus, urgency: Urgency) -> AgentIncident {
        AgentIncident {
            number,
            title: "Smoke in the kitchen".into(),
            service: "Home".into(),
            status,
            urgency,
            acked_by_me: false,
            created_at: 0,
        }
    }

    #[test]
    fn alerts_stay_while_triggered() {
        let list = vec![
            incident(1, IncidentStatus::Triggered, Urgency::Emergency),
            incident(2, IncidentStatus::Acknowledged, Urgency::Emergency),
        ];
        let alert = |n, status| Alerted {
            incident: incident(n, status, Urgency::Emergency),
            style: Style::Banner,
            sound: false,
        };
        let triggered = IncidentStatus::Triggered;
        assert!(alert_stays(&alert(1, triggered), &list));
        assert!(
            !alert_stays(&alert(2, triggered), &list),
            "acknowledged by anyone closes it"
        );
        assert!(
            !alert_stays(&alert(3, triggered), &list),
            "resolved: gone from the list"
        );
        assert!(
            alert_stays(&alert(4, IncidentStatus::Resolved), &list),
            "a Resolved rule's banner stays until its time is up"
        );
    }

    #[test]
    fn alerts_are_grouped_by_style_worst_first() {
        let alert = |n, u, style| Alerted {
            incident: incident(n, IncidentStatus::Triggered, u),
            style,
            sound: false,
        };
        let alerts: HashMap<i64, Alerted> = [
            (1, alert(1, Urgency::Urgent, Style::Popup)),
            (2, alert(2, Urgency::Emergency, Style::Popup)),
            (3, alert(3, Urgency::Emergency, Style::Banner)),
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
        let mut acked = incident(7, IncidentStatus::Acknowledged, Urgency::Emergency);
        acked.acked_by_me = true;
        let orange = incident(8, IncidentStatus::Acknowledged, Urgency::Urgent);
        let list = vec![orange, acked];
        let set: HashSet<i64> = [7, 8, 9].into();
        let (colour, v) = framed(&list, &set);
        assert_eq!(colour, Some(Colour::Red));
        assert_eq!(v[0].number, 7);
        let t = bar_text(&v, 6 * 60_000);
        assert_eq!(
            t,
            "Emergency · Home · #7 · Smoke in the kitchen · acknowledged by you · active 6 min · +1 more"
        );
        assert_eq!(pill_text(&v), "#7 · 2");
        assert_eq!(framed(&[], &set).0, None);
        assert_eq!(worst(&list), Some(Colour::Red));
    }
}
