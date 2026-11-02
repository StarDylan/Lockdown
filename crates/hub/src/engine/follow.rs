//! Mark as triggered, presence and Follow, and the summary for MQTT.

use super::*;

impl Engine {
    /// Back to Triggered: clears every ack, full alerts return, escalation
    /// continues from the current step with fresh timers.
    pub(super) async fn unack(
        &self,
        alarm: &AlarmRow,
        actor: &Actor,
        reason: Option<&str>,
        why: &str,
    ) -> Result<()> {
        sqlx::query("DELETE FROM alarm_acks WHERE alarm_id = ?")
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        sqlx::query("UPDATE alarms SET state = 'triggered' WHERE id = ?")
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        self.cancel(alarm.id, &["snooze_end", "ack_timeout", "step", "repeat"])
            .await?;
        self.event(
            alarm.id,
            actor,
            "unack",
            reason,
            None,
            json!({ "why": why }),
        )
        .await?;
        let alarm = db::alarm(&self.db, alarm.id)
            .await?
            .context("alarm vanished")?;

        let route = self.route(&alarm.route);
        let cur = alarm.current_step.max(1) as usize;
        if let Some(until) = self.quiet_until(&alarm, cur) {
            // Quiet hours: the step and the repeats go out when they end.
            self.schedule(Some(alarm.id), "step", cur as i64, until, None)
                .await?;
            self.schedule(Some(alarm.id), "repeat", 0, until, None)
                .await?;
            self.note_quiet(&alarm, "alerts", until).await?;
        } else {
            self.realert(&alarm).await?;
        }
        if let Some(cur_def) = route.steps.get(cur - 1) {
            for (i, s) in route.steps.iter().enumerate().skip(cur) {
                self.schedule(
                    Some(alarm.id),
                    "step",
                    i as i64 + 1,
                    self.now() + (s.delay - cur_def.delay).max(0),
                    None,
                )
                .await?;
            }
        }
        Ok(())
    }

    /// Full alerts again for everyone already notified.
    async fn realert(&self, alarm: &AlarmRow) -> Result<()> {
        let people = db::people(&self.db).await?;
        let endpoints: Vec<(String, Option<String>)> = sqlx::query_as(
            "SELECT DISTINCT person_id, device_id FROM deliveries
             WHERE alarm_id = ? AND kind IN ('push', 'desktop') ORDER BY person_id",
        )
        .bind(alarm.id)
        .fetch_all(&self.db)
        .await?;
        for (person, device) in endpoints {
            let Some(p) = people.iter().find(|p| p.id == person) else {
                continue;
            };
            let ep = match device {
                Some(d) => Endpoint::Desktop { person, device: d },
                None => Endpoint::Phone { person },
            };
            self.send(alarm, p, &ep, alarm.current_step, PushKind::Alert)
                .await?;
        }
        self.ensure_repeat(alarm).await
    }

    // ---------------------------------------------------------------- presence & Follow

    /// Records a presence value. If it changed, Follow re-checks unacked
    /// alarms once the change has held for the settle time.
    pub async fn presence_changed(
        &self,
        person: &str,
        field: Field,
        value: Option<bool>,
    ) -> Result<()> {
        let _g = self.lock.lock().await;
        if db::person(&self.db, person).await?.is_none() {
            return Ok(());
        }
        let now = self.now();
        if self
            .presence
            .set(&self.db, person, field, value, now)
            .await?
        {
            tracing::debug!(person, field = field.as_str(), ?value, "presence changed");
            self.schedule(
                None,
                "follow",
                0,
                now + SETTLE,
                Some(json!({ "person": person, "field": field.as_str(), "value": value })),
            )
            .await?;
        }
        Ok(())
    }

    /// Follow: re-resolve the current step of every unacked alarm and send
    /// to anyone who now matches.
    pub(super) async fn follow_all(&self) -> Result<()> {
        let alarms: Vec<AlarmRow> = sqlx::query_as(&format!(
            "SELECT {} FROM alarms WHERE state = 'triggered' AND held = 0 AND current_step > 0 AND level > 1",
            db::ALARM_COLS
        ))
        .fetch_all(&self.db)
        .await?;
        for alarm in alarms {
            let route = self.route(&alarm.route);
            let Some(def) = route.steps.get(alarm.current_step as usize - 1) else {
                continue;
            };
            // The held step reruns when quiet hours end.
            if self
                .quiet_until(&alarm, alarm.current_step as usize)
                .is_some()
            {
                continue;
            }
            let chain = self.chain(&def.chain_slug).await?;
            let (resolution, sent) = self
                .deliver_chain(&alarm, &chain, alarm.current_step as usize)
                .await?;
            let waiting = resolution.outcome == Outcome::Waiting;
            if waiting != alarm.waiting {
                sqlx::query("UPDATE alarms SET waiting = ? WHERE id = ?")
                    .bind(waiting)
                    .bind(alarm.id)
                    .execute(&self.db)
                    .await?;
            }
            if sent > 0 {
                let names = self.names(&resolution.people()).await?;
                self.event(
                    alarm.id,
                    &Actor::default(),
                    "rerouted",
                    None,
                    None,
                    json!({ "people": names, "text": format!("Follow: now reaching {}", names.join(", ")) }),
                )
                .await?;
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- views

    /// The highest active level and count, for MQTT and the metrics.
    pub async fn summary(&self) -> Result<Summary> {
        let active = db::active_alarms(&self.db).await?;
        Ok(Summary {
            level: active.iter().map(|a| a.level).max().unwrap_or(0),
            unacked_level: active
                .iter()
                .filter(|a| a.state() == AlarmState::Triggered && !a.held)
                .map(|a| a.level)
                .max()
                .unwrap_or(0),
            active_count: active.len(),
            drill: active.iter().any(|a| a.is_drill),
            alarms: active
                .iter()
                .map(|a| SummaryAlarm {
                    id: a.id,
                    title: a.title.clone(),
                    level: a.level,
                    state: a.state.clone(),
                    drill: a.is_drill,
                })
                .collect(),
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    /// Highest level among active alarms, 0 if none.
    pub level: i64,
    /// Highest level among alarms nobody has acked yet.
    pub unacked_level: i64,
    pub active_count: usize,
    pub drill: bool,
    pub alarms: Vec<SummaryAlarm>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SummaryAlarm {
    pub id: i64,
    pub title: String,
    pub level: i64,
    pub state: String,
    pub drill: bool,
}

pub(super) fn step_text(step: usize, chain: &str, names: &[String], outcome: &Outcome) -> String {
    let who = match outcome {
        Outcome::Waiting => "waiting for someone to match".to_string(),
        Outcome::Skipped => "nobody matched, skipped".to_string(),
        _ if names.is_empty() => "nobody reachable".to_string(),
        Outcome::EmergencyEveryone => format!("everyone, every device ({})", names.join(", ")),
        Outcome::CriticalNeverWaits => format!(
            "nobody matched, so everyone's phones ({})",
            names.join(", ")
        ),
        _ => names.join(", "),
    };
    format!("Step {step}: {chain}: {who}")
}
