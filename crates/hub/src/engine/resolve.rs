//! Resolving alarms, `depends`, reconciliation with Grafana, drills.

use super::*;

impl Engine {
    /// Grafana says the source recovered.
    pub(super) async fn source_recovered(&self, alarm: &AlarmRow) -> Result<()> {
        if alarm.is_active() {
            if alarm.is_drill {
                return Ok(());
            }
            self.resolve(alarm, "grafana", &Actor::default(), None, None)
                .await?;
            return Ok(());
        }
        // Resolved by All clear or an acked event; the source has now recovered.
        sqlx::query("UPDATE alarms SET source_firing = 0 WHERE id = ?")
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        let mut text = "Grafana resolved.".to_string();
        if let Some(sid) = &alarm.silence_id {
            match self.grafana.delete_silence(sid).await {
                Ok(()) => text.push_str(" Silence removed."),
                Err(e) => tracing::warn!("couldn't remove silence {sid}: {e:#}"),
            }
            sqlx::query("UPDATE alarms SET silence_id = NULL WHERE id = ?")
                .bind(alarm.id)
                .execute(&self.db)
                .await?;
        }
        self.event(
            alarm.id,
            &Actor::default(),
            "resolved",
            None,
            None,
            json!({ "text": text }),
        )
        .await
    }

    pub(super) async fn resolve(
        &self,
        alarm: &AlarmRow,
        by: &str,
        actor: &Actor,
        reason: Option<&str>,
        note: Option<&str>,
    ) -> Result<()> {
        let now = self.now();
        let source_firing = by != "grafana" && !alarm.is_drill;
        sqlx::query(
            "UPDATE alarms SET state = 'resolved', resolved_at = ?, resolved_by = ?, source_firing = ?,
                waiting = 0 WHERE id = ?",
        )
        .bind(now)
        .bind(by)
        .bind(source_firing)
        .bind(alarm.id)
        .execute(&self.db)
        .await?;
        self.cancel_all(alarm.id).await?;
        let action = match by {
            "all_clear" => "all_clear",
            _ => "resolved",
        };
        let text = match by {
            "grafana" => "Grafana resolved.".to_string(),
            "event_ack" => "Ended by acknowledgement (event).".to_string(),
            _ => format!("All clear, {}.", reason.unwrap_or("Other")),
        };
        self.event(
            alarm.id,
            actor,
            action,
            reason,
            note,
            json!({ "text": text, "by": by }),
        )
        .await?;
        tracing::info!(alarm = alarm.id, by, "alarm resolved");
        if !alarm.is_drill {
            self.annotate(
                format!("Lockdown: {} resolved", alarm.title),
                vec!["lockdown", "resolved"],
            );
        }

        // "All clear" push to everyone who was alerted.
        let resolved = db::alarm(&self.db, alarm.id)
            .await?
            .context("alarm vanished")?;
        let people = db::people(&self.db).await?;
        for id in self.notified(alarm.id).await? {
            if let Some(p) = people.iter().find(|p| p.id == id) {
                let ep = Endpoint::Phone { person: id.clone() };
                self.send(&resolved, p, &ep, resolved.current_step, PushKind::AllClear)
                    .await?;
            }
        }

        // Alarms that depend on this one may now speak up.
        self.release_children(&alarm.alertname).await
    }

    pub(super) async fn release_children(&self, parent: &str) -> Result<()> {
        let still: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM alarms WHERE alertname = ? AND state != 'resolved'",
        )
        .bind(parent)
        .fetch_one(&self.db)
        .await?;
        if still > 0 {
            return Ok(());
        }
        let held: Vec<i64> = sqlx::query_scalar(
            "SELECT id FROM alarms WHERE depends = ? AND held = 1 AND state != 'resolved'",
        )
        .bind(parent)
        .fetch_all(&self.db)
        .await?;
        for id in held {
            sqlx::query("UPDATE alarms SET held = 0 WHERE id = ?")
                .bind(id)
                .execute(&self.db)
                .await?;
            self.event(
                id,
                &Actor::default(),
                "rerouted",
                None,
                None,
                json!({ "text": format!("{parent} resolved, so this alarm now notifies") }),
            )
            .await?;
            let a = db::alarm(&self.db, id).await?.context("alarm vanished")?;
            if a.state() == AlarmState::Triggered {
                self.start_escalation(&a).await?;
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- reconciliation

    /// Compares Grafana's active alerts with the hub's alarms: creates any
    /// the hub missed, and resolves any Grafana no longer has.
    pub async fn reconcile(&self, alerts: Vec<ActiveAlert>) -> Result<()> {
        {
            let _g = self.lock.lock().await;
            let lockdown: Vec<&ActiveAlert> = alerts
                .iter()
                .filter(|a| {
                    a.labels
                        .get("severity")
                        .is_some_and(|s| s.parse::<Level>().is_ok())
                })
                .collect();
            let keys: HashSet<String> = lockdown.iter().map(|a| label_key(&a.labels)).collect();

            for a in &lockdown {
                let level: Level = a.labels["severity"].parse().unwrap_or(Level::Warning);
                // Respect silences (including All clear's). Quiet hours hold
                // back everything below Level 5 (safety rule 1).
                if a.status.silenced() || (a.status.muted() && level < Level::Emergency) {
                    continue;
                }
                let key = label_key(&a.labels);
                if self.find_by_key(&key).await?.is_none() {
                    tracing::info!(alertname = ?a.labels.get("alertname"), "reconciliation found a missed alert");
                    self.alert_locked(IncomingAlert {
                        labels: a.labels.clone(),
                        annotations: a.annotations.clone(),
                        fingerprint: a.fingerprint.clone(),
                        firing: true,
                        source: Source::Reconcile,
                    })
                    .await?;
                }
            }

            let tracked: Vec<AlarmRow> = sqlx::query_as(&format!(
                "SELECT {} FROM alarms WHERE is_drill = 0 AND (state != 'resolved' OR source_firing = 1)",
                db::ALARM_COLS
            ))
            .fetch_all(&self.db)
            .await?;
            for alarm in tracked {
                let is_lockdown = alarm
                    .labels()
                    .get("severity")
                    .is_some_and(|s| s.parse::<Level>().is_ok());
                if is_lockdown && !keys.contains(&alarm.label_key) {
                    tracing::info!(alarm = alarm.id, "no longer firing in Grafana");
                    self.source_recovered(&alarm).await?;
                }
            }
        }
        self.bump();
        Ok(())
    }

    // ---------------------------------------------------------------- drills

    pub async fn drill(&self, level: Level, route: Option<&str>, by: &Actor) -> Result<i64> {
        let id = {
            let _g = self.lock.lock().await;
            let mut labels = Labels::new();
            labels.insert("alertname".into(), "Test alarm".into());
            labels.insert("severity".into(), level.label().into());
            labels.insert("route".into(), route.unwrap_or(DEFAULT_ROUTE).into());
            labels.insert("lockdown_drill".into(), db::random_token()[..8].to_string());
            let mut annotations = Labels::new();
            annotations.insert("summary".into(), "Test alarm".into());
            annotations.insert("description".into(), format!("Drill at {level}"));
            let a = IncomingAlert {
                labels,
                annotations,
                fingerprint: None,
                firing: true,
                source: Source::Reconcile,
            };
            let key = label_key(&a.labels);
            let id = self.create_alarm(&a, &key, None, true).await?;
            self.event(
                id,
                by,
                "note",
                None,
                Some("Drill started"),
                json!({ "drill": true }),
            )
            .await?;
            id
        };
        self.bump();
        Ok(id)
    }
}
