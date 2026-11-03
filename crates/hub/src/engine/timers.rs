//! Timeline events and the persisted timer queue (P6).

use super::*;

impl Engine {
    // ---------------------------------------------------------------- events

    pub(super) async fn event(
        &self,
        alarm_id: i64,
        actor: &Actor,
        action: &str,
        reason: Option<&str>,
        note: Option<&str>,
        data: serde_json::Value,
    ) -> Result<()> {
        let data = if let Some(via) = &actor.via {
            let mut d = data;
            if let Some(o) = d.as_object_mut() {
                o.insert("via".into(), json!(via));
            } else {
                d = json!({ "via": via });
            }
            d
        } else {
            data
        };
        sqlx::query(
            "INSERT INTO alarm_events (alarm_id, at, actor_person_id, device_id, action, reason, note, data_json)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(alarm_id)
        .bind(self.now())
        .bind(&actor.person)
        .bind(&actor.device)
        .bind(action)
        .bind(reason)
        .bind(note.filter(|n| !n.trim().is_empty()))
        .bind(if data.is_null() { None } else { Some(data.to_string()) })
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub(super) fn annotate(&self, text: String, tags: Vec<&'static str>) {
        let grafana = self.grafana.clone();
        let at = self.now();
        tokio::spawn(async move {
            if let Err(e) = grafana.annotate(at, &text, &tags).await {
                tracing::debug!("annotation failed: {e:#}");
            }
        });
    }

    // ---------------------------------------------------------------- timers

    pub(super) async fn schedule(
        &self,
        alarm_id: Option<i64>,
        kind: &str,
        step: i64,
        due_at: Millis,
        data: Option<serde_json::Value>,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO timers (alarm_id, kind, step, due_at, data_json) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(alarm_id)
        .bind(kind)
        .bind(step)
        .bind(due_at)
        .bind(data.map(|d| d.to_string()))
        .execute(&self.db)
        .await?;
        self.timers_changed.notify_one();
        Ok(())
    }

    pub(super) async fn cancel(&self, alarm_id: i64, kinds: &[&str]) -> Result<()> {
        for k in kinds {
            sqlx::query("DELETE FROM timers WHERE alarm_id = ? AND kind = ?")
                .bind(alarm_id)
                .bind(k)
                .execute(&self.db)
                .await?;
        }
        Ok(())
    }

    pub(super) async fn cancel_all(&self, alarm_id: i64) -> Result<()> {
        sqlx::query("DELETE FROM timers WHERE alarm_id = ?")
            .bind(alarm_id)
            .execute(&self.db)
            .await?;
        Ok(())
    }

    /// The next due time, if any.
    pub async fn next_due(&self) -> Result<Option<Millis>> {
        Ok(sqlx::query_scalar("SELECT MIN(due_at) FROM timers")
            .fetch_one(&self.db)
            .await?)
    }

    /// Runs every timer that is due. Returns the next due time.
    pub async fn run_due(&self) -> Result<Option<Millis>> {
        loop {
            let _g = self.lock.lock().await;
            let row: Option<TimerTuple> = sqlx::query_as(
                "SELECT id, alarm_id, kind, step, data_json FROM timers
                 WHERE due_at <= ? ORDER BY due_at, id LIMIT 1",
            )
            .bind(self.now())
            .fetch_optional(&self.db)
            .await?;
            let Some((id, alarm_id, kind, step, data_json)) = row else {
                break;
            };
            sqlx::query("DELETE FROM timers WHERE id = ?")
                .bind(id)
                .execute(&self.db)
                .await?;
            let t = TimerRow {
                id,
                alarm_id,
                kind,
                step,
                data_json,
            };
            if let Err(e) = self.fire_timer(&t).await {
                tracing::error!(timer = t.id, kind = %t.kind, "timer failed: {e:#}");
            }
            drop(_g);
            self.bump();
        }
        self.next_due().await
    }

    pub(super) async fn fire_timer(&self, t: &TimerRow) -> Result<()> {
        if t.kind == "follow" {
            let d: serde_json::Value =
                serde_json::from_str(t.data_json.as_deref().unwrap_or("{}"))?;
            let person = d["person"].as_str().unwrap_or_default();
            let field = Field::parse(d["field"].as_str().unwrap_or_default());
            let value = d["value"].as_bool();
            // Only if the change held for the whole settle time.
            if d.get("device").is_some() && !self.agent_still(&d) {
                return Ok(());
            }
            if let Some(f) = field {
                if self.presence.value(person, f) != value {
                    return Ok(());
                }
            }
            return self.follow_all().await;
        }
        let Some(alarm_id) = t.alarm_id else {
            return Ok(());
        };
        let Some(a) = db::alarm(&self.db, alarm_id).await? else {
            return Ok(());
        };
        if !a.is_active() {
            return Ok(());
        }
        match t.kind.as_str() {
            "step" => {
                if a.state() == AlarmState::Triggered && !a.held {
                    self.run_step(&a, t.step as usize).await?;
                }
            }
            "repeat" => self.repeat(&a).await?,
            "snooze_end" => {
                if a.state() == AlarmState::Acknowledged {
                    self.unack(&a, &Actor::default(), Some("Snooze ended"), "snooze_end")
                        .await?;
                }
            }
            "ack_timeout" => {
                if a.state() == AlarmState::Acknowledged {
                    self.unack(&a, &Actor::default(), Some("Ack timed out"), "ack_timeout")
                        .await?;
                }
            }
            other => tracing::warn!("unknown timer kind {other}"),
        }
        Ok(())
    }
}
