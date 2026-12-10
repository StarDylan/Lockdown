//! The messages on the Home Assistant WebSocket (homeassistant.md,
//! "Connection"). Each is a JSON object with a `type`.

use crate::db::Catalog;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// From Home Assistant.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum In {
    Hello {
        #[serde(default)]
        ha_version: String,
        #[serde(default)]
        version: String,
    },
    Catalog(Catalog),
    /// Entity ID → state, for the watched entities.
    States {
        states: HashMap<String, String>,
    },
    CallResult {
        id: u64,
        ok: bool,
        #[serde(default)]
        error: Option<String>,
    },
    /// A `lockdown.trigger`, `lockdown.acknowledge` or `lockdown.resolve`
    /// call; `data` holds its fields, with `action` among them.
    Action {
        id: u64,
        data: Value,
    },
    /// A button on a phone notification was pressed.
    PushAction {
        /// `LOCKDOWN_ACK_<incident>_<contact method>`.
        action: String,
        /// The phone's `sourceDeviceID`, when HA gave one.
        #[serde(default)]
        device: Option<String>,
    },
    Ping,
    Pong,
}

/// To Home Assistant.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Out {
    /// The entities whose states the hub needs now.
    Watch {
        entities: Vec<String>,
    },
    /// One delivery: `service` is e.g. `notify.mobile_app_x` or `script.turn_on`.
    Call {
        id: u64,
        service: String,
        data: Value,
    },
    /// The answer to an `action`: the API's answer, or a plain-language error.
    ActionResult {
        id: u64,
        ok: bool,
        #[serde(skip_serializing_if = "Value::is_null")]
        answer: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Snapshot(Snapshot),
    /// For `event.lockdown_incident`.
    Incident {
        event: &'static str,
        #[serde(flatten)]
        incident: Brief,
    },
    Ping,
    Pong,
}

/// Lockdown's state, for the entities.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Snapshot {
    pub open: usize,
    pub triggered: usize,
    pub acknowledged: usize,
    /// "none", "low" or "high", counting only triggered incidents.
    pub highest_urgency: &'static str,
    /// The worst triggered incident.
    pub worst: Option<i64>,
    pub incidents: Vec<Brief>,
    pub services: Vec<ServiceState>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Brief {
    pub number: i64,
    pub title: String,
    pub service: String,
    pub status: String,
    pub urgency: String,
    pub priority: Option<String>,
    pub drill: bool,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ServiceState {
    pub id: i64,
    pub name: String,
    /// It has a triggered incident; the fields below describe the worst one.
    pub triggered: bool,
    pub incident: Option<i64>,
    pub urgency: Option<String>,
    pub priority: Option<String>,
}

/// The incident and contact method in a push button's action ID.
pub fn parse_ack(action: &str) -> Option<(i64, Option<i64>)> {
    let rest = action.strip_prefix("LOCKDOWN_ACK_")?;
    let mut parts = rest.split('_');
    let incident = parts.next()?.parse().ok()?;
    let method = parts.next().and_then(|m| m.parse().ok());
    Some((incident, method))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn messages_read_and_write_as_documented() {
        let hello: In = serde_json::from_value(
            json!({"type": "hello", "ha_version": "2026.2.3", "version": "0.3.0"}),
        )
        .unwrap();
        assert_eq!(
            hello,
            In::Hello {
                ha_version: "2026.2.3".into(),
                version: "0.3.0".into()
            }
        );
        let cat: In = serde_json::from_value(json!({"type": "catalog",
            "notify": [{"id": "notify.mobile_app_dylans_iphone", "name": "Dylan's iPhone", "mobile": true}],
            "scripts": [{"id": "script.flash_red"}]}))
        .unwrap();
        let In::Catalog(c) = cat else { panic!() };
        assert_eq!(c.phones().count(), 1);
        assert_eq!(c.name_of("script.flash_red"), Some("script.flash_red"));
        let out = serde_json::to_value(Out::Watch {
            entities: vec!["person.dylan".into()],
        })
        .unwrap();
        assert_eq!(out, json!({"type": "watch", "entities": ["person.dylan"]}));
        assert_eq!(
            serde_json::to_value(Out::Ping).unwrap(),
            json!({"type": "ping"})
        );
    }

    #[test]
    fn push_buttons_name_the_incident_and_the_phone() {
        assert_eq!(parse_ack("LOCKDOWN_ACK_1041_7"), Some((1041, Some(7))));
        assert_eq!(parse_ack("LOCKDOWN_ACK_1041"), Some((1041, None)));
        assert_eq!(parse_ack("SOMETHING_ELSE"), None);
    }
}
