//! Alarms raised over MQTT (D62), so a Home Assistant automation can
//! raise one with its ordinary "publish" action, no Grafana rule and no
//! config file. The payload is the same JSON as `POST /api/v1/alarms`:
//!
//! - `lockdown/alarms/raise`: `{"title": "Plant is dry", "level": "p-low",
//!   "key": "sensor.fern_moisture"}` raises it. Sent again with the same
//!   title and key while it's going, it changes nothing.
//! - `lockdown/alarms/resolve`: `{"title": "Plant is dry", "key":
//!   "sensor.fern_moisture"}` says the problem is over.
//!
//! Nobody is listening for an answer, so a request with a title always
//! raises an alarm (see `Engine::raise_request`). What can't be read at
//! all is logged and published on `lockdown/alarms/error`.

use crate::engine::{Actor, Engine, RaiseError, RaiseRequest, Source};

pub const RAISE_TOPIC: &str = "lockdown/alarms/raise";
pub const RESOLVE_TOPIC: &str = "lockdown/alarms/resolve";
pub const ERROR_TOPIC: &str = "lockdown/alarms/error";

pub fn is_alarm_topic(topic: &str) -> bool {
    topic == RAISE_TOPIC || topic == RESOLVE_TOPIC
}

/// Handles one message. `Err` is what went wrong, in words.
pub async fn handle(engine: &Engine, topic: &str, payload: &[u8]) -> Result<(), String> {
    let mut r: RaiseRequest = serde_json::from_slice(payload).map_err(|e| {
        format!("expected JSON like {{\"title\": \"Plant is dry\", \"level\": \"p-low\", \"key\": \"fern\"}}: {e}")
    })?;
    if topic == RESOLVE_TOPIC {
        r.resolved = true;
    }
    let by = Actor {
        via: Some("MQTT".into()),
        ..Actor::default()
    };
    match engine.raise_request(r, Source::Mqtt, &by).await {
        Ok(_) => Ok(()),
        // Already over, or never raised: nothing to do.
        Err(RaiseError::NotFound(_)) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
