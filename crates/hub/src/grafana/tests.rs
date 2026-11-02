use super::*;

#[test]
fn label_key_ignores_internal_labels_and_order() {
    let mut a = Labels::new();
    a.insert("alertname".into(), "Fridge too warm".into());
    a.insert("severity".into(), "warning".into());
    let mut b = a.clone();
    b.insert("__alert_rule_uid__".into(), "abc".into());
    assert_eq!(label_key(&a), label_key(&b));
    b.insert("room".into(), "kitchen".into());
    assert_ne!(label_key(&a), label_key(&b));
}

#[test]
fn parses_a_grafana_webhook() {
    let body = r#"{
      "receiver": "Lockdown: Everyone", "status": "firing", "orgId": 1,
      "alerts": [{
        "status": "firing",
        "labels": {"alertname": "Smoke in the kitchen", "severity": "emergency", "grafana_folder": "Home"},
        "annotations": {"summary": "Kitchen smoke detector"},
        "startsAt": "2026-11-02T17:31:15-08:00", "endsAt": "0001-01-01T00:00:00Z",
        "generatorURL": "http://grafana/alerting/grafana/x/view",
        "fingerprint": "5b3c1d8e2f7a9c40", "values": {"A": 1}
      }],
      "groupLabels": {}, "commonLabels": {}, "commonAnnotations": {},
      "externalURL": "http://grafana/", "version": "1", "groupKey": "{}:{}",
      "truncatedAlerts": 0, "title": "[FIRING:1]", "state": "alerting", "message": ""
    }"#;
    let p: WebhookPayload = serde_json::from_str(body).unwrap();
    assert_eq!(p.alerts.len(), 1);
    assert_eq!(p.alerts[0].labels["severity"], "emergency");
    assert_eq!(p.alerts[0].fingerprint.as_deref(), Some("5b3c1d8e2f7a9c40"));
}

#[test]
fn active_alert_states() {
    let a: ActiveAlert = serde_json::from_str(
        r#"{"labels":{"alertname":"x"},"status":{"state":"suppressed","silencedBy":[],"inhibitedBy":[]}}"#,
    )
    .unwrap();
    assert!(a.status.muted());
    assert!(!a.status.silenced());
}
