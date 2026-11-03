//! Home Assistant MQTT discovery: the hub's own entities, and three per
//! desktop computer (D48).

use super::{DRILL_SET_TOPIC, DRILL_STATE_TOPIC, STATE_TOPIC, STATUS_TOPIC};
use crate::agents::AgentState;
use crate::db::DeviceRow;
use serde_json::{json, Value};

fn device() -> Value {
    json!({
        "identifiers": ["lockdown_hub"],
        "name": "Lockdown",
        "manufacturer": "Lockdown",
        "model": "lockdown-hub",
        "sw_version": env!("CARGO_PKG_VERSION"),
    })
}

/// `(topic, config)` for each discovery entity.
pub fn discovery() -> Vec<(String, Value)> {
    let avail = json!([{ "topic": STATUS_TOPIC }]);
    vec![
        (
            "homeassistant/sensor/lockdown/level/config".into(),
            json!({
                "name": "Level",
                "object_id": "lockdown_level",
                "unique_id": "lockdown_level",
                "state_topic": STATE_TOPIC,
                "value_template": "{{ value_json.level }}",
                "json_attributes_topic": STATE_TOPIC,
                "icon": "mdi:alarm-light",
                "availability": avail,
                "device": device(),
            }),
        ),
        (
            "homeassistant/sensor/lockdown/active_count/config".into(),
            json!({
                "name": "Active count",
                "object_id": "lockdown_active_count",
                "unique_id": "lockdown_active_count",
                "state_topic": STATE_TOPIC,
                "value_template": "{{ value_json.active_count }}",
                "icon": "mdi:counter",
                "availability": avail,
                "device": device(),
            }),
        ),
        (
            "homeassistant/binary_sensor/lockdown/hub/config".into(),
            json!({
                "name": "Hub",
                "object_id": "lockdown_hub",
                "unique_id": "lockdown_hub",
                "state_topic": STATUS_TOPIC,
                "payload_on": "online",
                "payload_off": "offline",
                "device_class": "connectivity",
                "device": device(),
            }),
        ),
        (
            "homeassistant/switch/lockdown/drill_mode/config".into(),
            json!({
                "name": "Drill mode",
                "object_id": "lockdown_drill_mode",
                "unique_id": "lockdown_drill_mode",
                "state_topic": DRILL_STATE_TOPIC,
                "command_topic": DRILL_SET_TOPIC,
                "payload_on": "ON",
                "payload_off": "OFF",
                "icon": "mdi:test-tube",
                "availability": avail,
                "device": device(),
            }),
        ),
    ]
}

/// Where one computer's state is published (retained).
pub fn computer_topic(id: &str) -> String {
    format!("lockdown/computer/{id}")
}

/// The three entities for one computer, e.g.
/// `binary_sensor.lockdown_dylans_mac_in_use`.
pub fn computer_discovery(d: &DeviceRow) -> Vec<(String, Value)> {
    let topic = computer_topic(&d.id);
    let dev = json!({
        "identifiers": [format!("lockdown_computer_{}", d.id)],
        "name": d.name,
        "manufacturer": "Lockdown",
        "model": "Lockdown agent",
        "sw_version": d.version,
        "via_device": "lockdown_hub",
    });
    let avail = json!([{ "topic": STATUS_TOPIC }]);
    let entity = |kind: &str, key: &str, name: &str, extra: Value| {
        let id = format!("lockdown_{}_{key}", d.id);
        let mut c = json!({
            "name": name,
            "object_id": id,
            "unique_id": id,
            "state_topic": topic,
            "availability": avail,
            "device": dev,
        });
        if let (Some(c), Some(e)) = (c.as_object_mut(), extra.as_object()) {
            c.extend(e.clone());
        }
        (
            format!("homeassistant/{kind}/lockdown_{}/{key}/config", d.id),
            c,
        )
    };
    vec![
        entity(
            "binary_sensor",
            "online",
            "Online",
            json!({ "device_class": "connectivity", "value_template": "{{ value_json.online }}" }),
        ),
        entity(
            "binary_sensor",
            "in_use",
            "In use",
            json!({ "device_class": "occupancy", "value_template": "{{ value_json.in_use }}" }),
        ),
        entity(
            "sensor",
            "alarms_showing",
            "Alarms showing",
            json!({
                "value_template": "{{ value_json.showing }}",
                "json_attributes_topic": topic,
                "json_attributes_template": "{{ {'alarm_ids': value_json.alarm_ids} | tojson }}",
                "icon": "mdi:monitor-eye",
            }),
        ),
    ]
}

/// One computer's retained state. Offline computers aren't in use and
/// show nothing.
pub fn computer_payload(live: Option<&AgentState>) -> Value {
    let on = |b: bool| if b { "ON" } else { "OFF" };
    let ids = live.map(|s| s.showing.clone()).unwrap_or_default();
    json!({
        "online": on(live.is_some()),
        "in_use": on(live.is_some_and(|s| s.presence.in_use)),
        "showing": ids.len(),
        "alarm_ids": ids,
    })
}
