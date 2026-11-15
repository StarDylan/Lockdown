//! Real alarms raised through the API (D61) or over MQTT, e.g. by a Home
//! Assistant automation (D62). They go through the same path as
//! Grafana's: same dedup by labels, same escalation and rules. Their
//! "source" is the script or automation: it says when the problem is
//! over, so Grafana's reconciliation leaves them alone and All clear
//! makes no Grafana silence.

use super::*;

/// The label that marks an alarm as raised from outside Grafana, and how.
pub const API_SOURCE_LABEL: &str = "lockdown_source";

/// Where an alarm that didn't come from Grafana was raised.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Api,
    Mqtt,
}

impl Source {
    /// The `lockdown_source` label value, and `source` in the API.
    pub fn label(self) -> &'static str {
        match self {
            Source::Api => "api",
            Source::Mqtt => "mqtt",
        }
    }
}
/// The script's own name for the problem, so repeating itself is harmless.
pub const API_KEY_LABEL: &str = "lockdown_key";

#[derive(Debug, Clone)]
pub struct ApiAlarm {
    pub source: Source,
    pub title: String,
    /// None over MQTT when the level was missing or unknown: the alarm
    /// is still raised, at the default level, and its timeline says so.
    pub level: Option<Level>,
    pub policy: Option<String>,
    pub person: Option<String>,
    pub backup: Option<String>,
    /// `condition` (ends when the script resolves it, or All clear) or `event`.
    pub event: bool,
    pub depends: Option<String>,
    pub description: Option<String>,
    /// Same key while active: the same alarm. None: always a new one.
    pub key: Option<String>,
}

impl AlarmRow {
    /// How it was raised, if not by a Grafana rule.
    pub fn outside_source(&self) -> Option<Source> {
        match self.labels().get(API_SOURCE_LABEL).map(String::as_str) {
            Some("api") => Some(Source::Api),
            Some("mqtt") => Some(Source::Mqtt),
            _ => None,
        }
    }

    /// Raised through the API or over MQTT rather than by a Grafana rule.
    pub fn is_from_api(&self) -> bool {
        self.outside_source().is_some()
    }
}

fn api_labels(source: Source, title: &str, key: &str) -> Labels {
    let mut labels = Labels::new();
    labels.insert("alertname".into(), title.into());
    labels.insert(API_SOURCE_LABEL.into(), source.label().into());
    labels.insert(API_KEY_LABEL.into(), key.into());
    labels
}

impl Engine {
    /// Raises a real alarm. Returns its id, and false if an alarm with the
    /// same key and title was already going (nothing new is sent then).
    pub async fn raise(&self, spec: ApiAlarm, by: &Actor) -> Result<(i64, bool)> {
        let out = {
            let _g = self.lock.lock().await;
            let key = spec
                .key
                .clone()
                .unwrap_or_else(|| db::random_token()[..12].to_string());
            let mut labels = api_labels(spec.source, &spec.title, &key);
            if let Some(level) = spec.level {
                labels.insert("severity".into(), level.label().into());
            }
            for (k, v) in [
                ("policy", &spec.policy),
                ("person", &spec.person),
                ("backup", &spec.backup),
                ("depends", &spec.depends),
            ] {
                if let Some(v) = v.as_ref().filter(|v| !v.is_empty()) {
                    labels.insert(k.into(), v.clone());
                }
            }
            if spec.event {
                labels.insert("kind".into(), "event".into());
            }
            // The key and title identify it; level and routing don't, so a
            // script that changes its mind about the level doesn't double up.
            let label_key = label_key(&api_labels(spec.source, &spec.title, &key));
            if let Some(a) = self.find_by_key(&label_key).await? {
                (a.id, false)
            } else {
                let mut annotations = Labels::new();
                annotations.insert("summary".into(), spec.title.clone());
                if let Some(d) = spec.description.filter(|d| !d.is_empty()) {
                    annotations.insert("description".into(), d);
                }
                let a = IncomingAlert {
                    labels,
                    annotations,
                    fingerprint: None,
                    firing: true,
                };
                let id = self.create_alarm(&a, &label_key, false).await?;
                let text = match (spec.source, &by.person) {
                    (Source::Api, Some(_)) => "raised it through the API.",
                    (Source::Api, None) => "Raised through the API.",
                    (Source::Mqtt, _) => "Raised over MQTT.",
                };
                self.event(id, by, "source", None, None, json!({ "text": text }))
                    .await?;
                (id, true)
            }
        };
        self.bump();
        Ok(out)
    }

    /// The script says the problem is over: like Grafana resolving its alert.
    pub async fn source_ended(&self, alarm_id: i64, by: &Actor) -> Result<()> {
        {
            let _g = self.lock.lock().await;
            let alarm = db::alarm(&self.db, alarm_id)
                .await?
                .ok_or_else(|| anyhow!("no alarm {alarm_id}"))?;
            if !alarm.is_from_api() {
                bail!("only an alarm raised through the API can be resolved by it; Grafana resolves its own");
            }
            if !alarm.is_active() && !alarm.source_firing {
                return Ok(());
            }
            let text = match (alarm.outside_source(), &by.person) {
                (Some(Source::Mqtt), _) => "The automation says it's over.",
                (_, Some(_)) => "said through the API that it's over.",
                _ => "The API says it's over.",
            };
            self.event(alarm.id, by, "source", None, None, json!({ "text": text }))
                .await?;
            self.source_recovered(&alarm).await?;
        }
        self.bump();
        Ok(())
    }

    /// The alarm a script's key points at, if it's still going.
    pub async fn api_alarm_by_key(
        &self,
        source: Source,
        title: &str,
        key: &str,
    ) -> Result<Option<AlarmRow>> {
        self.find_by_key(&label_key(&api_labels(source, title, key)))
            .await
    }
}
