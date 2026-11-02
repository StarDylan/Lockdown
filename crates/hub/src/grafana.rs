//! Grafana: the webhook the hub receives, and the HTTP API the hub calls.

use anyhow::{bail, Context, Result};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub type Labels = BTreeMap<String, String>;

/// Grafana's webhook contact point body (only the fields the hub uses).
#[derive(Debug, Clone, Deserialize)]
pub struct WebhookPayload {
    #[serde(default)]
    pub alerts: Vec<WebhookAlert>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WebhookAlert {
    pub status: String,
    #[serde(default)]
    pub labels: Labels,
    #[serde(default)]
    pub annotations: Labels,
    #[serde(default)]
    pub fingerprint: Option<String>,
}

/// One alert from `/api/alertmanager/grafana/api/v2/alerts`.
#[derive(Debug, Clone, Deserialize)]
pub struct ActiveAlert {
    #[serde(default)]
    pub labels: Labels,
    #[serde(default)]
    pub annotations: Labels,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub status: ActiveAlertStatus,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveAlertStatus {
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub silenced_by: Vec<String>,
    #[serde(default)]
    #[allow(dead_code)]
    pub inhibited_by: Vec<String>,
}

impl ActiveAlertStatus {
    pub fn silenced(&self) -> bool {
        !self.silenced_by.is_empty()
    }
    /// Suppressed without a silence: a mute timing (quiet hours) or inhibition.
    pub fn muted(&self) -> bool {
        self.state == "suppressed" && !self.silenced()
    }
}

/// Labels that identify the alert series. Grafana's internal `__…__`
/// labels are left out because the webhook and the alerts API don't agree
/// on them.
pub fn public_labels(labels: &Labels) -> Labels {
    labels
        .iter()
        .filter(|(k, _)| !k.starts_with("__"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// A stable key for an alert series, the same from the webhook and from
/// the active alerts API.
pub fn label_key(labels: &Labels) -> String {
    let mut h = Sha256::new();
    for (k, v) in public_labels(labels) {
        h.update(k.as_bytes());
        h.update([0]);
        h.update(v.as_bytes());
        h.update([0]);
    }
    hex::encode(&h.finalize()[..12])
}

#[derive(Debug, Clone, Serialize)]
pub struct ContactPoint {
    pub uid: String,
    pub name: String,
    pub url: String,
    pub bearer: String,
}

/// What the engine and the sync code need from Grafana; faked in tests.
#[async_trait]
pub trait GrafanaOps: Send + Sync {
    async fn policy_tree(&self) -> Result<Value>;
    async fn put_policy_tree(&self, tree: &Value) -> Result<()>;
    /// Creates or updates a webhook contact point. Returns its uid.
    async fn upsert_contact_point(&self, cp: &ContactPoint) -> Result<String>;
    async fn active_alerts(&self) -> Result<Vec<ActiveAlert>>;
    /// Returns the silence id.
    async fn create_silence(
        &self,
        labels: &Labels,
        ends_at_ms: i64,
        comment: &str,
    ) -> Result<String>;
    async fn delete_silence(&self, id: &str) -> Result<()>;
    async fn annotate(&self, at_ms: i64, text: &str, tags: &[&str]) -> Result<()>;
}

pub struct GrafanaClient {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl GrafanaClient {
    pub fn new(base: &str, token: &str) -> Result<Self> {
        Ok(GrafanaClient {
            base: base.trim_end_matches('/').to_string(),
            token: token.to_string(),
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()?,
        })
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http
            .request(method, format!("{}{}", self.base, path))
            .bearer_auth(&self.token)
    }

    async fn send(rb: reqwest::RequestBuilder, what: &str) -> Result<reqwest::Response> {
        let resp = rb
            .send()
            .await
            .with_context(|| format!("grafana: {what}"))?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!(
                "grafana: {what}: {status}: {}",
                body.chars().take(500).collect::<String>()
            );
        }
        Ok(resp)
    }
}

#[async_trait]
impl GrafanaOps for GrafanaClient {
    async fn policy_tree(&self) -> Result<Value> {
        let r = Self::send(
            self.req(reqwest::Method::GET, "/api/v1/provisioning/policies"),
            "read policy tree",
        )
        .await?;
        Ok(r.json().await?)
    }

    async fn put_policy_tree(&self, tree: &Value) -> Result<()> {
        // Without provenance, so the routes stay editable in Grafana's UI.
        Self::send(
            self.req(reqwest::Method::PUT, "/api/v1/provisioning/policies")
                .header("X-Disable-Provenance", "true")
                .json(tree),
            "write policy tree",
        )
        .await?;
        Ok(())
    }

    async fn upsert_contact_point(&self, cp: &ContactPoint) -> Result<String> {
        let body = json!({
            "uid": cp.uid,
            "name": cp.name,
            "type": "webhook",
            "settings": {
                "url": cp.url,
                "httpMethod": "POST",
                "authorization_scheme": "Bearer",
                "authorization_credentials": cp.bearer,
            },
            "disableResolveMessage": false,
        });
        let existing: Vec<Value> = Self::send(
            self.req(reqwest::Method::GET, "/api/v1/provisioning/contact-points"),
            "list contact points",
        )
        .await?
        .json()
        .await?;
        let exists = existing
            .iter()
            .any(|c| c.get("uid").and_then(Value::as_str) == Some(cp.uid.as_str()));
        // Created with provenance (no X-Disable-Provenance), so Grafana's UI
        // shows them as provisioned: edited only in the hub (P5).
        if exists {
            Self::send(
                self.req(
                    reqwest::Method::PUT,
                    &format!("/api/v1/provisioning/contact-points/{}", cp.uid),
                )
                .json(&body),
                "update contact point",
            )
            .await?;
        } else {
            Self::send(
                self.req(reqwest::Method::POST, "/api/v1/provisioning/contact-points")
                    .json(&body),
                "create contact point",
            )
            .await?;
        }
        Ok(cp.uid.clone())
    }

    async fn active_alerts(&self) -> Result<Vec<ActiveAlert>> {
        let r = Self::send(
            self.req(
                reqwest::Method::GET,
                "/api/alertmanager/grafana/api/v2/alerts?active=true&silenced=true&inhibited=true",
            ),
            "list active alerts",
        )
        .await?;
        Ok(r.json().await?)
    }

    async fn create_silence(
        &self,
        labels: &Labels,
        ends_at_ms: i64,
        comment: &str,
    ) -> Result<String> {
        let matchers: Vec<Value> = public_labels(labels)
            .iter()
            .map(|(k, v)| json!({"name": k, "value": v, "isRegex": false, "isEqual": true}))
            .collect();
        let ends = chrono::DateTime::from_timestamp_millis(ends_at_ms)
            .unwrap_or_default()
            .to_rfc3339();
        let body = json!({
            "matchers": matchers,
            "startsAt": chrono::Utc::now().to_rfc3339(),
            "endsAt": ends,
            "createdBy": "Lockdown",
            "comment": comment,
        });
        let r: Value = Self::send(
            self.req(
                reqwest::Method::POST,
                "/api/alertmanager/grafana/api/v2/silences",
            )
            .json(&body),
            "create silence",
        )
        .await?
        .json()
        .await?;
        r.get("silenceID")
            .and_then(Value::as_str)
            .map(str::to_string)
            .context("grafana: create silence: no silenceID in response")
    }

    async fn delete_silence(&self, id: &str) -> Result<()> {
        Self::send(
            self.req(
                reqwest::Method::DELETE,
                &format!("/api/alertmanager/grafana/api/v2/silence/{id}"),
            ),
            "delete silence",
        )
        .await?;
        Ok(())
    }

    async fn annotate(&self, at_ms: i64, text: &str, tags: &[&str]) -> Result<()> {
        Self::send(
            self.req(reqwest::Method::POST, "/api/annotations")
                .json(&json!({"time": at_ms, "text": text, "tags": tags})),
            "create annotation",
        )
        .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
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
}
