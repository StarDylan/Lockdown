//! MQTT payloads and discovery ids.

use super::*;
use crate::db::DeviceRow;
use lockdown_protocol::AgentPresence;

#[test]
fn discovery_entities_have_the_documented_ids() {
    let ids: Vec<String> = discovery()
        .iter()
        .map(|(_, c)| c["object_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        ids,
        [
            "lockdown_level",
            "lockdown_active_count",
            "lockdown_hub",
            "lockdown_drill_mode"
        ]
    );
}

#[test]
fn state_with_nothing_active() {
    let s = Summary {
        level: 0,
        unacked_level: 0,
        active_count: 0,
        drill: false,
        alarms: vec![],
    };
    let p = state_payload(&s);
    assert_eq!(p["level"], 0);
    assert_eq!(p["level_name"], "none");
}

#[test]
fn credentials_from_url_or_settings() {
    let o = options(&MqttConfig {
        url: "mqtt://lockdown:pw@mosquitto:1884".into(),
        username: None,
        password: None,
    })
    .unwrap();
    assert_eq!(o.broker_address(), ("mosquitto".to_string(), 1884));
    assert_eq!(
        o.credentials(),
        Some(("lockdown".to_string(), "pw".to_string()))
    );
}

fn mac() -> DeviceRow {
    DeviceRow {
        id: "dylans_mac".into(),
        person_id: "dylan".into(),
        name: "Dylan's Mac".into(),
        os: Some("macos".into()),
        paired_at: None,
        last_seen_at: None,
        version: Some("0.1.0".into()),
        has_stream_deck: false,
    }
}

#[test]
fn each_computer_gets_online_in_use_and_showing() {
    let ids: Vec<String> = discovery::computer_discovery(&mac())
        .iter()
        .map(|(_, c)| c["object_id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        ids,
        [
            "lockdown_dylans_mac_online",
            "lockdown_dylans_mac_in_use",
            "lockdown_dylans_mac_alarms_showing"
        ]
    );
}

#[test]
fn an_offline_computer_is_not_in_use() {
    let off = discovery::computer_payload(None);
    assert_eq!(
        (off["online"].as_str(), off["in_use"].as_str()),
        (Some("OFF"), Some("OFF"))
    );
    let live = crate::agents::AgentState {
        presence: AgentPresence { in_use: true },
        showing: vec![4],
    };
    let on = discovery::computer_payload(Some(&live));
    assert_eq!(on["in_use"], "ON");
    assert_eq!(on["showing"], 1);
}
