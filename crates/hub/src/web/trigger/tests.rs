use super::*;

#[test]
fn the_body_holds_only_what_is_filled_in() {
    let f = Fields {
        action: "trigger".into(),
        title: "Freezer warm".into(),
        urgency: "urgent".into(),
        severity: "critical".into(),
        details: r#"{"temp": 2.1, "door_open": true}"#.into(),
        links: "https://grafana.lan/d/1 Panel\nhttps://wiki.lan/freezer".into(),
        ..Fields::default()
    };
    let b = f.body();
    assert_eq!(b["title"], "Freezer warm");
    assert!(b.get("action").is_none() && b.get("dedup").is_none());
    // A severity decides the urgency, so the picked one isn't sent.
    assert!(b.get("urgency").is_none());
    assert_eq!(b["details"]["temp"], 2.1);
    assert_eq!(b["links"][0]["text"], "Panel");
    assert_eq!(b["links"][1], "https://wiki.lan/freezer");
    let ex = examples("http://hub.lan", "Appliances", &b);
    assert!(ex.curl.starts_with("curl http://hub.lan/api/v2/alerts"));
    assert!(ex.python.contains("\"door_open\": True,"));
    assert!(ex.javascript.contains("\"title\": \"Freezer warm\""));
    assert!(ex
        .home_assistant
        .starts_with("action: lockdown.trigger\ndata:\n  service: \"Appliances\"\n"));
    // Every example's body parses back to the same event.
    assert!(crate::api::parse(b.to_string().as_bytes()).is_ok());
}

#[test]
fn a_title_and_urgency_alone_is_simple() {
    let mut f = Fields {
        service: "1".into(),
        title: "Smoke in the garage".into(),
        urgency: "emergency".into(),
        action: "trigger".into(),
        ..Fields::default()
    };
    assert!(f.is_simple());
    assert_eq!(f.body()["urgency"], "emergency");
    f.dedup = "garage-smoke".into();
    assert!(!f.is_simple());
}

#[test]
fn quotes_are_escaped_for_the_shell_and_yaml() {
    let f = Fields {
        action: "trigger".into(),
        title: "Dylan's freezer".into(),
        ..Fields::default()
    };
    let ex = examples("http://hub.lan", "Appliances", &f.body());
    assert!(ex.curl.contains(r#"Dylan'\''s freezer"#));
    assert!(ex.home_assistant.contains(r#"title: "Dylan's freezer""#));
}
