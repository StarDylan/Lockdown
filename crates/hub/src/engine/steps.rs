//! Running a step: resolve its chain, deliver, schedule repeats.

use super::follow::step_text;
use super::*;

impl Engine {
    pub(super) async fn run_step(&self, alarm: &AlarmRow, step: usize) -> Result<()> {
        let route = self.route(&alarm.route);
        let Some(def) = route.steps.get(step - 1) else {
            return Ok(());
        };
        let chain = self.chain(&def.chain_slug).await?;
        sqlx::query("UPDATE alarms SET current_step = ? WHERE id = ?")
            .bind(step as i64)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;

        // A step can raise the level.
        let settings = db::route_settings(&self.db, &alarm.route).await?;
        if let Some(&raise) = settings.raises.get(&step) {
            if i64::from(raise) > alarm.level {
                sqlx::query("UPDATE alarms SET level = ? WHERE id = ?")
                    .bind(i64::from(raise))
                    .bind(alarm.id)
                    .execute(&self.db)
                    .await?;
                let to = Level::from_number(raise.into()).unwrap_or(Level::Emergency);
                self.event(
                    alarm.id,
                    &Actor::default(),
                    "raise",
                    None,
                    None,
                    json!({ "from": alarm.level, "to": raise, "step": step, "text": format!("Raised to {to}") }),
                )
                .await?;
            }
        }
        let mut alarm = db::alarm(&self.db, alarm.id)
            .await?
            .context("alarm vanished")?;

        let mut repeat = def.repeat;
        if alarm.level() >= Level::Emergency {
            repeat = repeat.min(EMERGENCY_REPEAT);
        }
        sqlx::query("UPDATE alarms SET repeat_interval_ms = ? WHERE id = ?")
            .bind(repeat)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        alarm.repeat_interval_ms = Some(repeat);

        // Quiet hours: run the step again when they end.
        if let Some(until) = self.quiet_until(&alarm, step) {
            self.schedule(Some(alarm.id), "step", step as i64, until, None)
                .await?;
            return self
                .note_quiet(&alarm, &format!("step {step}"), until)
                .await;
        }

        let (resolution, sent) = self.deliver_chain(&alarm, &chain, step).await?;
        let names = self.names(&resolution.people()).await?;
        let waiting = resolution.outcome == Outcome::Waiting;
        sqlx::query("UPDATE alarms SET waiting = ? WHERE id = ?")
            .bind(waiting)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        self.event(
            alarm.id,
            &Actor::default(),
            "step",
            None,
            None,
            json!({
                "step": step,
                "chain": chain.slug,
                "chain_name": chain.name,
                "people": names,
                "new": sent,
                "outcome": resolution.outcome,
                "text": step_text(step, &chain.name, &names, &resolution.outcome),
            }),
        )
        .await?;
        Ok(())
    }

    pub(super) async fn names(&self, ids: &[String]) -> Result<Vec<String>> {
        let people = db::people(&self.db).await?;
        Ok(ids
            .iter()
            .map(|id| {
                people
                    .iter()
                    .find(|p| &p.id == id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| id.clone())
            })
            .collect())
    }

    /// Resolves the chain and sends to every endpoint not already alerted
    /// at this level. Returns the resolution and how many were sent.
    pub(super) async fn deliver_chain(
        &self,
        alarm: &AlarmRow,
        chain: &Chain,
        step: usize,
    ) -> Result<(routing::Resolution, usize)> {
        let (people, ctx) = self.people_ctx().await?;
        let actx = AlarmCtx {
            level: alarm.level(),
            person: alarm.person.clone(),
            backup: alarm.backup.clone(),
        };
        let resolution = routing::resolve(chain, &actx, &ctx);

        let already: Vec<(String, Option<String>, i64)> = sqlx::query_as(
            "SELECT person_id, device_id, MAX(level) FROM deliveries
             WHERE alarm_id = ? AND kind IN ('push', 'desktop') AND outcome = 'sent'
             GROUP BY person_id, device_id",
        )
        .bind(alarm.id)
        .fetch_all(&self.db)
        .await?;
        let mut sent = 0;
        for ep in &resolution.endpoints {
            let (person, device) = match ep {
                Endpoint::Phone { person } => (person, None),
                Endpoint::Desktop { person, device } => (person, Some(device.clone())),
            };
            let done = already
                .iter()
                .any(|(p, d, lvl)| p == person && d == &device && *lvl >= alarm.level);
            if done {
                continue;
            }
            let Some(row) = people.iter().find(|p| &p.id == person) else {
                continue;
            };
            self.send(alarm, row, ep, step as i64, PushKind::Alert)
                .await?;
            sent += 1;
        }
        if sent > 0 {
            self.ensure_repeat(alarm).await?;
        }
        Ok((resolution, sent))
    }

    pub(super) async fn ensure_repeat(&self, alarm: &AlarmRow) -> Result<()> {
        let Some(interval) = alarm.repeat_interval_ms.filter(|i| *i > 0) else {
            return Ok(());
        };
        let due = self.now() + interval;
        let existing: Option<Millis> = sqlx::query_scalar(
            "SELECT MIN(due_at) FROM timers WHERE alarm_id = ? AND kind = 'repeat'",
        )
        .bind(alarm.id)
        .fetch_one(&self.db)
        .await?;
        match existing {
            None => {
                self.schedule(Some(alarm.id), "repeat", 0, due, None)
                    .await?
            }
            // A raise can make repeats more frequent: pull the next one in.
            Some(at) if at > due => {
                self.cancel(alarm.id, &["repeat"]).await?;
                self.schedule(Some(alarm.id), "repeat", 0, due, None)
                    .await?;
            }
            Some(_) => {}
        }
        Ok(())
    }
}
