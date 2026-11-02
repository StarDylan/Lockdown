//! The HTTP client for Grafana's provisioning and Alertmanager APIs.

use super::*;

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

    async fn mute_timings(&self) -> Result<Value> {
        let r = Self::send(
            self.req(reqwest::Method::GET, "/api/v1/provisioning/mute-timings"),
            "read mute timings",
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

    async fn delete_contact_point(&self, uid: &str) -> Result<()> {
        Self::send(
            self.req(
                reqwest::Method::DELETE,
                &format!("/api/v1/provisioning/contact-points/{uid}"),
            ),
            "delete contact point",
        )
        .await?;
        Ok(())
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
