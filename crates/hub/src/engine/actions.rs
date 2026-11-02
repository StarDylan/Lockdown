//! People's actions on alarms (`alarm-lifecycle.md` § Actions).

use super::*;

impl Engine {
    // ---------------------------------------------------------------- actions

    /// Runs a person's action on an alarm (`alarm-lifecycle.md` § Actions).
    pub async fn act(&self, alarm_id: i64, action: Action, actor: &Actor) -> Result<()> {
        {
            let _g = self.lock.lock().await;
            let alarm = db::alarm(&self.db, alarm_id)
                .await?
                .ok_or_else(|| anyhow!("no alarm {alarm_id}"))?;
            self.act_locked(&alarm, action, actor).await?;
        }
        self.bump();
        Ok(())
    }

    pub(super) async fn act_locked(
        &self,
        alarm: &AlarmRow,
        action: Action,
        actor: &Actor,
    ) -> Result<()> {
        let state = alarm.state();
        match action {
            Action::Ack { note } => {
                let person = actor
                    .person
                    .as_deref()
                    .ok_or_else(|| anyhow!("acknowledging needs a person"))?;
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                self.ack(alarm, person, actor, note.as_deref()).await
            }
            Action::Unack { reason } => {
                if state != AlarmState::Acknowledged {
                    bail!("only an acknowledged alarm can be marked as triggered");
                }
                self.unack(alarm, actor, reason.as_deref(), "unack").await
            }
            Action::Snooze { until, note } => {
                if state != AlarmState::Acknowledged {
                    bail!("only an acknowledged alarm can be snoozed");
                }
                if until <= self.now() {
                    bail!("snooze must end in the future");
                }
                self.cancel(alarm.id, &["snooze_end", "ack_timeout"])
                    .await?;
                self.schedule(Some(alarm.id), "snooze_end", 0, until, None)
                    .await?;
                self.event(
                    alarm.id,
                    actor,
                    "snooze",
                    None,
                    note.as_deref(),
                    json!({ "until": until, "text": format!("Snoozed until {}", clock_time(until)) }),
                )
                .await
            }
            Action::EscalateNow { note } => {
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                let route = self.route(&alarm.route);
                let next = alarm.current_step as usize + 1;
                if next > route.steps.len() {
                    bail!("there is no further step to escalate to");
                }
                self.event(
                    alarm.id,
                    actor,
                    "escalate",
                    None,
                    note.as_deref(),
                    json!({ "step": next }),
                )
                .await?;
                // Later steps keep their spacing, counted from now.
                self.cancel(alarm.id, &["step"]).await?;
                if state == AlarmState::Triggered {
                    let base = route.steps[next - 1].delay;
                    for (i, s) in route.steps.iter().enumerate().skip(next) {
                        self.schedule(
                            Some(alarm.id),
                            "step",
                            i as i64 + 1,
                            self.now() + (s.delay - base).max(0),
                            None,
                        )
                        .await?;
                    }
                }
                if alarm.held {
                    sqlx::query("UPDATE alarms SET held = 0 WHERE id = ?")
                        .bind(alarm.id)
                        .execute(&self.db)
                        .await?;
                }
                self.run_step(alarm, next).await
            }
            Action::AllClear { reason, details } => {
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                if !alarm.is_drill {
                    // Silence the series in Grafana until the source recovers.
                    let comment = format!(
                        "All clear in Lockdown ({}){}",
                        reason.label(),
                        details
                            .as_deref()
                            .map(|d| format!(": {d}"))
                            .unwrap_or_default()
                    );
                    match self
                        .grafana
                        .create_silence(&alarm.labels(), self.now() + ALL_CLEAR_SILENCE, &comment)
                        .await
                    {
                        Ok(sid) => {
                            sqlx::query("UPDATE alarms SET silence_id = ? WHERE id = ?")
                                .bind(&sid)
                                .bind(alarm.id)
                                .execute(&self.db)
                                .await?;
                        }
                        Err(e) => {
                            tracing::warn!(alarm = alarm.id, "couldn't create silence: {e:#}")
                        }
                    }
                }
                self.resolve(
                    alarm,
                    "all_clear",
                    actor,
                    Some(reason.label()),
                    details.as_deref(),
                )
                .await
            }
            Action::Reopen { reason } => {
                if !(state == AlarmState::Resolved
                    && alarm.resolved_by.as_deref() == Some("all_clear")
                    && alarm.source_firing)
                {
                    bail!("only an alarm cleared with All clear, whose source is still firing, can be reopened");
                }
                if let Some(sid) = &alarm.silence_id {
                    if let Err(e) = self.grafana.delete_silence(sid).await {
                        tracing::warn!("couldn't remove silence {sid}: {e:#}");
                    }
                }
                sqlx::query("DELETE FROM alarm_acks WHERE alarm_id = ?")
                    .bind(alarm.id)
                    .execute(&self.db)
                    .await?;
                sqlx::query(
                    "UPDATE alarms SET state = 'triggered', resolved_at = NULL, resolved_by = NULL,
                        silence_id = NULL, current_step = 0, level = original_level WHERE id = ?",
                )
                .bind(alarm.id)
                .execute(&self.db)
                .await?;
                // Fresh deliveries from step 1.
                sqlx::query(
                    "DELETE FROM deliveries WHERE alarm_id = ? AND kind IN ('push', 'desktop')",
                )
                .bind(alarm.id)
                .execute(&self.db)
                .await?;
                self.event(
                    alarm.id,
                    actor,
                    "reopen",
                    reason.as_deref(),
                    None,
                    json!({}),
                )
                .await?;
                let a = db::alarm(&self.db, alarm.id)
                    .await?
                    .context("alarm vanished")?;
                self.start_escalation(&a).await
            }
            Action::Note { note } => {
                if note.trim().is_empty() {
                    bail!("the note is empty");
                }
                self.event(alarm.id, actor, "note", None, Some(&note), json!({}))
                    .await
            }
        }
    }

    pub(super) async fn ack(
        &self,
        alarm: &AlarmRow,
        person: &str,
        actor: &Actor,
        note: Option<&str>,
    ) -> Result<()> {
        let now = self.now();
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO alarm_acks (alarm_id, person_id, acked_at, device_id) VALUES (?, ?, ?, ?)",
        )
        .bind(alarm.id)
        .bind(person)
        .bind(now)
        .bind(&actor.device)
        .execute(&self.db)
        .await?
        .rows_affected();
        if inserted == 0 {
            // Already acked; a note still gets recorded.
            if let Some(n) = note.filter(|n| !n.trim().is_empty()) {
                self.event(alarm.id, actor, "note", None, Some(n), json!({}))
                    .await?;
            }
            return Ok(());
        }
        self.event(alarm.id, actor, "ack", None, note, json!({}))
            .await?;

        if alarm.state() == AlarmState::Triggered {
            // The first ack stops later escalation steps (D16).
            sqlx::query(
                "UPDATE alarms SET state = 'acknowledged', first_acked_at = COALESCE(first_acked_at, ?),
                    waiting = 0 WHERE id = ?",
            )
            .bind(now)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
            self.cancel(alarm.id, &["step"]).await?;
            if !alarm.is_drill {
                let name = self.names(&[person.to_string()]).await?.join("");
                self.annotate(
                    format!("Lockdown: {} acknowledged by {name}", alarm.title),
                    vec!["lockdown", "acknowledged"],
                );
            }
            let settings = db::route_settings(&self.db, &alarm.route).await?;
            if let Some(mins) = settings.ack_timeout_minutes.filter(|m| *m > 0) {
                self.cancel(alarm.id, &["ack_timeout"]).await?;
                self.schedule(Some(alarm.id), "ack_timeout", 0, now + mins * MINUTE, None)
                    .await?;
            }
        }

        // Their phone's alert can go; others keep theirs.
        if let Some(p) = db::person(&self.db, person).await? {
            if let Some(service) = &p.ha_notify_service {
                if let Err(e) = self.notifier.clear_push(service, alarm.id).await {
                    tracing::debug!("clear push failed: {e:#}");
                }
            }
        }

        if alarm.kind == "event" {
            let a = db::alarm(&self.db, alarm.id)
                .await?
                .context("alarm vanished")?;
            self.resolve(&a, "event_ack", actor, None, None).await?;
        } else if self.unacked_recipients(alarm.id).await?.is_empty() {
            self.cancel(alarm.id, &["repeat"]).await?;
        }
        Ok(())
    }
}
