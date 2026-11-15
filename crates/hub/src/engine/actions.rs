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
            Action::Ack => {
                let person = actor
                    .person
                    .as_deref()
                    .ok_or_else(|| anyhow!("acknowledging needs a person"))?;
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                self.ack(alarm, person, actor).await
            }
            Action::Unack => {
                if state != AlarmState::Acknowledged {
                    bail!("only an acknowledged alarm can be marked as triggered");
                }
                self.unack(alarm, actor, "unack").await
            }
            Action::Snooze { until } => {
                if state != AlarmState::Acknowledged {
                    bail!("only an acknowledged alarm can be snoozed");
                }
                if until <= self.now() {
                    bail!("snooze must end in the future");
                }
                self.cancel(alarm.id, &["snooze_end"]).await?;
                self.schedule(Some(alarm.id), "snooze_end", 0, until, None)
                    .await?;
                self.event(
                    alarm.id,
                    actor,
                    "snooze",
                    None,
                    None,
                    json!({ "until": until, "text": format!("Snoozed until {}", clock_time(until)) }),
                )
                .await
            }
            Action::EscalateNow => {
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                let policy = self.policy(&alarm.policy).await?;
                let next = alarm.current_layer as usize + 1;
                if next > policy.layers.len() {
                    bail!("there is no further layer to escalate to");
                }
                self.event(
                    alarm.id,
                    actor,
                    "escalate",
                    None,
                    None,
                    json!({ "layer": next }),
                )
                .await?;
                // Later layers keep their spacing, counted from now.
                self.cancel(alarm.id, &["layer"]).await?;
                if state == AlarmState::Triggered {
                    self.schedule_layers_after(alarm, next).await?;
                }
                if alarm.held {
                    sqlx::query("UPDATE alarms SET held = 0 WHERE id = ?")
                        .bind(alarm.id)
                        .execute(&self.db)
                        .await?;
                }
                self.run_layer(alarm, next).await
            }
            Action::AllClear { reason } => {
                if state == AlarmState::Resolved {
                    bail!("this alarm is already resolved");
                }
                if !alarm.is_drill && !alarm.is_from_api() {
                    // Silence the series in Grafana until the source recovers.
                    let comment = format!("All clear in Lockdown ({})", reason.label());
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
                self.resolve(alarm, "all_clear", actor, Some(reason.label()))
                    .await
            }
            Action::Reopen => {
                if !(state == AlarmState::Resolved
                    && alarm.resolved_by.as_deref() == Some("all_clear")
                    && (alarm.source_firing || alarm.is_drill))
                {
                    bail!("only an alarm cleared with All clear, whose source is still firing, can be reopened");
                }
                if let Some(sid) = &alarm.silence_id {
                    if let Err(e) = self.grafana.delete_silence(sid).await {
                        tracing::warn!("couldn't remove silence {sid}: {e:#}");
                    }
                }
                for table in ["alarm_acks", "alarm_people"] {
                    sqlx::query(&format!("DELETE FROM {table} WHERE alarm_id = ?"))
                        .bind(alarm.id)
                        .execute(&self.db)
                        .await?;
                }
                sqlx::query(
                    "UPDATE alarms SET state = 'triggered', resolved_at = NULL, resolved_by = NULL,
                        silence_id = NULL, current_layer = 0, level = original_level WHERE id = ?",
                )
                .bind(alarm.id)
                .execute(&self.db)
                .await?;
                self.event(alarm.id, actor, "reopen", None, None, json!({}))
                    .await?;
                let a = db::alarm(&self.db, alarm.id)
                    .await?
                    .context("alarm vanished")?;
                self.start_escalation(&a).await
            }
            Action::SetNote { note } => {
                let note = note.trim();
                if note == alarm.note.as_deref().unwrap_or("") {
                    return Ok(());
                }
                sqlx::query("UPDATE alarms SET note = ? WHERE id = ?")
                    .bind(Some(note).filter(|n| !n.is_empty()))
                    .bind(alarm.id)
                    .execute(&self.db)
                    .await?;
                let text = if note.is_empty() {
                    "cleared the note."
                } else {
                    "edited the note."
                };
                self.event(
                    alarm.id,
                    actor,
                    "note",
                    None,
                    Some(note),
                    json!({ "text": text }),
                )
                .await
            }
        }
    }

    /// Back to Triggered: clears every ack, and everyone reached so far
    /// starts their notification rules again (D55).
    pub(super) async fn unack(&self, alarm: &AlarmRow, actor: &Actor, why: &str) -> Result<()> {
        sqlx::query("DELETE FROM alarm_acks WHERE alarm_id = ?")
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        sqlx::query("UPDATE alarms SET state = 'triggered' WHERE id = ?")
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        self.cancel(alarm.id, &["snooze_end", "layer", "rule", "retry"])
            .await?;
        self.event(alarm.id, actor, "unack", None, None, json!({ "why": why }))
            .await?;
        let alarm = db::alarm(&self.db, alarm.id)
            .await?
            .context("alarm vanished")?;
        if alarm.held {
            return Ok(());
        }
        self.restart_rules(&alarm).await
    }

    pub(super) async fn ack(&self, alarm: &AlarmRow, person: &str, actor: &Actor) -> Result<()> {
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
            return Ok(());
        }
        self.event(alarm.id, actor, "ack", None, None, json!({}))
            .await?;

        if alarm.state() == AlarmState::Triggered {
            // The first ack stops later layers and everyone's remaining
            // rules (D55).
            sqlx::query(
                "UPDATE alarms SET state = 'acknowledged', first_acked_at = COALESCE(first_acked_at, ?)
                 WHERE id = ?",
            )
            .bind(now)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
            self.cancel(alarm.id, &["layer", "rule", "retry"]).await?;
            if !alarm.is_drill {
                let name = self.names(&[person.to_string()]).await?.join("");
                self.annotate(
                    format!("Lockdown: {} acknowledged by {name}", alarm.title),
                    vec!["lockdown", "acknowledged"],
                );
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
            self.resolve(&a, "event_ack", actor, None).await?;
        }
        Ok(())
    }
}
