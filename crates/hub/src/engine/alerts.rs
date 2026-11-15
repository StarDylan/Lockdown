//! Grafana alerts: new alarms and the start of escalation.

use super::*;

impl Engine {
    // ---------------------------------------------------------------- alerts

    pub(super) async fn find_by_key(&self, key: &str) -> Result<Option<AlarmRow>> {
        Ok(sqlx::query_as(&format!(
            "SELECT {} FROM alarms WHERE label_key = ? AND (state != 'resolved' OR source_firing = 1)
             ORDER BY id DESC LIMIT 1",
            db::ALARM_COLS
        ))
        .bind(key)
        .fetch_optional(&self.db)
        .await?)
    }

    /// A Grafana alert fired or resolved. Returns the alarm id it maps to.
    pub async fn alert(&self, a: IncomingAlert) -> Result<Option<i64>> {
        let id = {
            let _g = self.lock.lock().await;
            self.alert_locked(a).await?
        };
        self.bump();
        Ok(id)
    }

    pub(super) async fn alert_locked(&self, a: IncomingAlert) -> Result<Option<i64>> {
        let key = label_key(&a.labels);
        let existing = self.find_by_key(&key).await?;

        if !a.firing {
            let Some(alarm) = existing else {
                return Ok(None);
            };
            self.source_recovered(&alarm).await?;
            return Ok(Some(alarm.id));
        }

        if let Some(alarm) = existing {
            // Grafana repeating itself. A resolved alarm whose source still
            // fires (All clear, or an acked event) stays resolved.
            return Ok(Some(alarm.id));
        }

        let id = self.create_alarm(&a, &key, false).await?;
        Ok(Some(id))
    }

    pub(super) async fn create_alarm(
        &self,
        a: &IncomingAlert,
        key: &str,
        is_drill: bool,
    ) -> Result<i64> {
        let now = self.now();
        let labels = public_labels(&a.labels);
        // Things about the labels worth saying on the timeline.
        let mut notices = vec![];
        let level: Level = match labels.get("severity").map(|s| s.parse()) {
            Some(Ok(l)) => l,
            other => {
                notices.push(match other {
                    Some(_) => format!(
                        "The level {:?} isn't one Lockdown knows: using {}.",
                        labels["severity"],
                        Level::Medium
                    ),
                    None => format!("No level was given: using {}.", Level::Medium),
                });
                Level::Medium
            }
        };
        let alertname = labels
            .get("alertname")
            .cloned()
            .unwrap_or_else(|| "Alarm".into());
        let title = a
            .annotations
            .get("summary")
            .filter(|s| !s.is_empty())
            .cloned()
            .unwrap_or_else(|| alertname.clone());
        // `route` is the old name of the label; its values match the
        // ready-made policies.
        let policy = labels
            .get("policy")
            .or_else(|| labels.get("route"))
            .filter(|r| !r.is_empty())
            .cloned()
            .unwrap_or_else(|| DEFAULT_POLICY.to_string());
        let asked = policy;
        let policy = self.policy(&asked).await?;
        if policy.slug != asked {
            notices.push(format!(
                "There's no escalation policy {asked:?}: using {}.",
                policy.name
            ));
        }
        let policy = policy.slug;
        let kind = match labels.get("kind").map(String::as_str) {
            Some("event") => "event",
            _ => "condition",
        };
        let depends = labels.get("depends").cloned();
        let held = match &depends {
            Some(parent) => {
                let n: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM alarms WHERE alertname = ? AND state != 'resolved'",
                )
                .bind(parent)
                .fetch_one(&self.db)
                .await?;
                n > 0
            }
            None => false,
        };

        let id: i64 = sqlx::query_scalar(
            "INSERT INTO alarms (label_key, grafana_fingerprint, alertname, title, labels_json,
                annotations_json, level, original_level, policy, kind, person, backup, depends,
                state, held, is_drill, source_firing, fired_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'triggered', ?, ?, ?, ?) RETURNING id",
        )
        .bind(key)
        .bind(&a.fingerprint)
        .bind(&alertname)
        .bind(&title)
        .bind(serde_json::to_string(&labels)?)
        .bind(serde_json::to_string(&a.annotations)?)
        .bind(level.number())
        .bind(level.number())
        .bind(&policy)
        .bind(kind)
        .bind(labels.get("person"))
        .bind(labels.get("backup"))
        .bind(&depends)
        .bind(held)
        .bind(is_drill)
        .bind(!is_drill)
        .bind(now)
        .fetch_one(&self.db)
        .await?;

        let note = held.then(|| {
            format!(
                "Quiet while {} is active",
                depends.clone().unwrap_or_default()
            )
        });
        self.event(
            id,
            &Actor::default(),
            "triggered",
            None,
            note.as_deref(),
            json!({ "level": level.number(), "policy": policy, "drill": is_drill }),
        )
        .await?;
        for text in notices {
            self.event(
                id,
                &Actor::default(),
                "notice",
                None,
                None,
                json!({ "text": text }),
            )
            .await?;
        }
        tracing::info!(alarm = id, %alertname, %level, %policy, drill = is_drill, "alarm triggered");
        if !is_drill {
            self.annotate(
                format!("Lockdown: {title} triggered ({level})"),
                vec!["lockdown", "triggered"],
            );
        }

        if !held {
            let alarm = db::alarm(&self.db, id).await?.context("alarm vanished")?;
            self.start_escalation(&alarm).await?;
        }
        Ok(id)
    }
}
