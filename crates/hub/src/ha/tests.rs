use super::people::watched;
use super::*;

fn msg(level: Level, kind: PushKind) -> PushMessage {
    PushMessage {
        notify_service: "mobile_app_sams_iphone".into(),
        person_id: "sam".into(),
        alarm_id: 9,
        level,
        kind,
        title: "Freezer failing".into(),
        message: "P1 Critical · 2:14 AM".into(),
        url: "http://hub/alarms/9".into(),
        is_drill: false,
    }
}

#[test]
fn critical_pushes_sound_through_silent_mode() {
    let d = push_service_data(&msg(Level::Critical, PushKind::Alert));
    assert_eq!(d["data"]["push"]["interruption-level"], "critical");
    assert_eq!(d["data"]["push"]["sound"]["critical"], 1);
    assert_eq!(d["data"]["actions"][0]["action"], "LOCKDOWN_ACK:9:sam");
    assert_eq!(d["data"]["actions"][0]["title"], "Ack");
    // "Ack with note" is gone: the note is edited on the alarm's page (D57).
    assert_eq!(d["data"]["actions"][1]["action"], "URI");
    assert_eq!(d["data"]["tag"], "lockdown-9");
}

#[test]
fn interruption_levels_by_level() {
    let il = |l, k| push_service_data(&msg(l, k))["data"]["push"]["interruption-level"].clone();
    assert_eq!(il(Level::Low, PushKind::Alert), "passive");
    assert_eq!(il(Level::High, PushKind::Alert), "time-sensitive");
    assert_eq!(il(Level::Emergency, PushKind::Repeat), "critical");
    assert_eq!(il(Level::Emergency, PushKind::Test), "passive");
    assert!(push_service_data(&msg(Level::High, PushKind::Test))["data"]["actions"].is_null());
}

#[test]
fn websocket_url() {
    assert_eq!(
        ha_websocket_url("http://homeassistant:8123").unwrap(),
        "ws://homeassistant:8123/api/websocket"
    );
    assert_eq!(
        ha_websocket_url("https://ha.example/").unwrap(),
        "wss://ha.example/api/websocket"
    );
}

#[test]
fn unknown_states_are_unknown() {
    assert_eq!(db::state_matches("home", "home"), Some(true));
    assert_eq!(db::state_matches("home", "not_home"), Some(false));
    assert_eq!(db::state_matches("home, Office", "office"), Some(true));
    assert_eq!(db::state_matches("home", "unavailable"), None);
}

#[test]
fn any_entity_can_feed_presence() {
    let p = PersonRow {
        id: "dylan".into(),
        ha_home_entity: Some("binary_sensor.dylan_home".into()),
        home_states: "on".into(),
        ha_awake_entity: Some("input_boolean.dylan_awake".into()),
        awake_states: "on".into(),
        ..PersonRow::default()
    };
    let w = watched(&[p]);
    assert_eq!(w.len(), 2);
    assert_eq!(w[0].0, "binary_sensor.dylan_home");
    assert_eq!(w[1].2, Field::Awake);
}
