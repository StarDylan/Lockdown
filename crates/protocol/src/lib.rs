//! Types shared by the Lockdown hub, the desktop agent and the Stream Deck
//! plugin (`docs/v2/clients.md`), so none of them can drift apart: the
//! agent's sign-in (D47), its WebSocket messages and the incidents in them.

mod deck;
mod incident;

pub use deck::*;
pub use incident::*;
use serde::{Deserialize, Serialize};

/// What a computer reports about its user (D48).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPresence {
    /// Input in the last 5 minutes and the screen unlocked.
    pub in_use: bool,
}

/// Hub → agent, over `GET /ws/agent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HubMessage {
    /// First message after connecting: who this computer belongs to.
    Welcome {
        device_id: String,
        device_name: String,
        person_name: String,
    },
    /// Every open incident, worst first. Sent on connect and whenever the
    /// list changes; an incident missing from it has resolved.
    Snapshot {
        incidents: Vec<AgentIncident>,
    },
    /// A notification rule sent an alert to this computer. `delivery`
    /// is answered with `shown` once it's on screen.
    Notify {
        incident: AgentIncident,
        style: Style,
        /// The siren, with a takeover.
        sound: bool,
        delivery: u64,
    },
    /// The incident was acknowledged or resolved: close its alert. A
    /// takeover becomes the red frame and bar while the incident is open.
    Close {
        incident: i64,
    },
    Ping,
}

/// Agent → hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMessage {
    /// Sent once after connecting.
    Hello {
        version: String,
        /// `macos` or `windows`.
        os: String,
        has_stream_deck: bool,
    },
    /// Sent only when it changes (D48).
    Presence {
        presence: AgentPresence,
    },
    /// The alert for this delivery is on screen.
    Shown {
        delivery: u64,
    },
    Ack {
        incident: i64,
    },
    Resolve {
        incident: i64,
    },
    Pong,
}

// ---------------------------------------------------------------- sign-in (D47)
//
// 1. The agent listens on a loopback port and opens the system browser at
//    `<hub>/devices/link?name=…&os=…&port=…&state=…&challenge=…`, where
//    `challenge` is the base64url SHA-256 of a random `verifier`.
// 2. The person signs in to the hub page (OIDC) if they aren't already,
//    and confirms. The hub redirects the browser to
//    `http://127.0.0.1:<port>/lockdown-callback?code=…&state=…`.
// 3. The agent posts `TokenRequest` as JSON to `/devices/token` and gets
//    its long-lived token, sent as `Authorization: Bearer …` on
//    `/ws/agent`. Only the token's hash is stored on the hub.

pub const LINK_PATH: &str = "/devices/link";
pub const TOKEN_PATH: &str = "/devices/token";
pub const WS_PATH: &str = "/ws/agent";
pub const CALLBACK_PATH: &str = "/lockdown-callback";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRequest {
    pub code: String,
    pub verifier: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenResponse {
    pub device_id: String,
    pub token: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_tagged_json() {
        let m = AgentMessage::Ack { incident: 7 };
        assert_eq!(
            serde_json::to_string(&m).unwrap(),
            r#"{"type":"ack","incident":7}"#
        );
        let r: AgentMessage = serde_json::from_str(r#"{"type":"resolve","incident":7}"#).unwrap();
        assert_eq!(r, AgentMessage::Resolve { incident: 7 });
        let s: AgentMessage = serde_json::from_str(r#"{"type":"shown","delivery":3}"#).unwrap();
        assert_eq!(s, AgentMessage::Shown { delivery: 3 });
    }

    #[test]
    fn notify_carries_the_incident_and_style() {
        let n: HubMessage = serde_json::from_str(
            r#"{"type":"notify","style":"takeover","sound":true,"delivery":9,
                "incident":{"number":1041,"title":"Freezer warm","service":"Appliances",
                "status":"triggered","urgency":"high","priority":"P1","created_at":0}}"#,
        )
        .unwrap();
        let HubMessage::Notify {
            incident, style, ..
        } = n
        else {
            panic!("{n:?}")
        };
        assert_eq!(style, Style::Takeover);
        assert_eq!(incident.colour(), Colour::Red);
        assert_eq!(incident.heading(), "P1 · Appliances · #1041");
        assert!(!incident.acked_by_me && !incident.drill);
        let c: HubMessage = serde_json::from_str(r#"{"type":"close","incident":1041}"#).unwrap();
        assert_eq!(c, HubMessage::Close { incident: 1041 });
    }
}
