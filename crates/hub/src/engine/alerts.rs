//! Grafana alerts: new alarms, escalation start and the webhook backstop.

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
            if alarm.is_active() {
                if let Source::Webhook { chain } = &a.source {
                    self.backstop(&alarm, chain).await?;
                }
            }
            // A resolved alarm whose source still fires (All clear, or an
            // acked event) stays resolved.
            return Ok(Some(alarm.id));
        }

        let chain = match &a.source {
            Source::Webhook { chain } => Some(chain.clone()),
            Source::Reconcile => None,
        };
        let id = self.create_alarm(&a, &key, chain.as_deref(), false).await?;
        Ok(Some(id))
    }

    pub(super) async fn create_alarm(
        &self,
        a: &IncomingAlert,
        key: &str,
        via_chain: Option<&str>,
        is_drill: bool,
    ) -> Result<i64> {
        let now = self.now();
        let labels = public_labels(&a.labels);
        let level: Level = labels
            .get("severity")
            .and_then(|s| s.parse().ok())
            .unwrap_or(Level::Warning);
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
        let mut route = labels
            .get("route")
            .filter(|r| !r.is_empty())
            .cloned()
            .unwrap_or_else(|| DEFAULT_ROUTE.to_string());
        // A chain's contact point used outside the Lockdown routes: just that chain.
        if let Some(c) = via_chain {
            if !labels.contains_key("route") && !self.route_has_chain(&route, c) {
                route = format!("chain:{c}");
            }
        }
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
                annotations_json, level, original_level, route, kind, person, backup, depends,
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
        .bind(&route)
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
            json!({ "level": level.number(), "route": route, "drill": is_drill }),
        )
        .await?;
        tracing::info!(alarm = id, %alertname, %level, %route, drill = is_drill, "alarm triggered");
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

    /// Runs step 1 now and schedules the rest.
    pub(super) async fn start_escalation(&self, alarm: &AlarmRow) -> Result<()> {
        // Level 1 is recorded and listed, never delivered.
        if alarm.level() == Level::Info {
            return Ok(());
        }
        let route = self.route(&alarm.route);
        let base = route.steps.first().map(|s| s.delay).unwrap_or(0);
        let now = self.now();
        for (i, s) in route.steps.iter().enumerate().skip(1) {
            self.schedule(
                Some(alarm.id),
                "step",
                i as i64 + 1,
                now + (s.delay - base).max(0),
                None,
            )
            .await?;
        }
        self.run_step(alarm, 1).await
    }

    /// If Grafana's webhook for a later step arrives while the hub hasn't
    /// run it (a lost timer), run it now.
    pub(super) async fn backstop(&self, alarm: &AlarmRow, chain: &str) -> Result<()> {
        if alarm.state() != AlarmState::Triggered || alarm.held {
            return Ok(());
        }
        let route = self.route(&alarm.route);
        let base = route.steps.first().map(|s| s.delay).unwrap_or(0);
        let now = self.now();
        let due = route.steps.iter().enumerate().find(|(i, s)| {
            (*i as i64 + 1) > alarm.current_step
                && s.chain_slug == chain
                && now + 30 * SECOND >= alarm.fired_at + (s.delay - base)
        });
        if let Some((i, _)) = due {
            let step = i as i64 + 1;
            tracing::warn!(
                alarm = alarm.id,
                step,
                "running step from Grafana's webhook (backstop)"
            );
            sqlx::query("DELETE FROM timers WHERE alarm_id = ? AND kind = 'step' AND step <= ?")
                .bind(alarm.id)
                .bind(step)
                .execute(&self.db)
                .await?;
            self.run_step(alarm, step as usize).await?;
        }
        Ok(())
    }
}
