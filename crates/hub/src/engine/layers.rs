//! Running an escalation policy's layers, and each reached person's
//! notification rules (D55).

use super::*;

impl Engine {
    /// Runs layer 1 now and schedules the later layers.
    pub(super) async fn start_escalation(&self, alarm: &AlarmRow) -> Result<()> {
        self.schedule_layers_after(alarm, 1).await?;
        self.run_layer(alarm, 1).await
    }

    /// Schedules the layers after `from`, counted from now.
    pub(super) async fn schedule_layers_after(&self, alarm: &AlarmRow, from: usize) -> Result<()> {
        let policy = self.policy(&alarm.policy).await?;
        let starts = policy.starts();
        let Some(&base) = starts.get(from.saturating_sub(1)) else {
            return Ok(());
        };
        for (i, start) in starts.iter().enumerate().skip(from) {
            let due = self.now() + (start - base).max(0) * MINUTE;
            self.schedule(Some(alarm.id), "layer", i as i64 + 1, due, None)
                .await?;
        }
        Ok(())
    }

    /// Reaches a layer's people. Anyone the alarm hasn't reached yet starts
    /// their own notification rules.
    pub(super) async fn run_layer(&self, alarm: &AlarmRow, n: usize) -> Result<()> {
        let policy = self.policy(&alarm.policy).await?;
        let Some(layer) = policy.layers.get(n - 1) else {
            return Ok(());
        };
        sqlx::query("UPDATE alarms SET current_layer = ? WHERE id = ?")
            .bind(n as i64)
            .bind(alarm.id)
            .execute(&self.db)
            .await?;
        let people = db::people(&self.db).await?;
        let ctx = escalation::AlarmCtx {
            person: alarm.person.as_deref(),
            backup: alarm.backup.as_deref(),
        };
        let ids = escalation::resolve(layer, &ctx, &people);
        let mut new = vec![];
        for id in &ids {
            if self.reach(alarm, id, n).await? {
                new.push(id.clone());
            }
        }
        let who: Vec<String> = layer.targets.iter().map(|t| t.describe(&people)).collect();
        let names = self.names(&ids).await?;
        self.layer_event(alarm, n, who, names, new.len()).await?;
        // Safety rule 5: if none of that got through, try everyone.
        self.check_told(alarm.id).await
    }

    async fn layer_event(
        &self,
        alarm: &AlarmRow,
        n: usize,
        who: Vec<String>,
        names: Vec<String>,
        new: usize,
    ) -> Result<()> {
        self.event(
            alarm.id,
            &Actor::default(),
            "layer",
            None,
            None,
            json!({
                "layer": n,
                "people": names,
                "new": new,
                "text": format!(
                    "Layer {n} ({}): {}",
                    who.join(", "),
                    if names.is_empty() { "nobody".to_string() } else { Self::list_names(&names) }
                ),
            }),
        )
        .await
    }

    /// Starts a person's rules for this alarm, once. Returns whether they
    /// were newly reached.
    pub(super) async fn reach(&self, alarm: &AlarmRow, person: &str, layer: usize) -> Result<bool> {
        let inserted = sqlx::query(
            "INSERT OR IGNORE INTO alarm_people (alarm_id, person_id, layer, reached_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(alarm.id)
        .bind(person)
        .bind(layer as i64)
        .bind(self.now())
        .execute(&self.db)
        .await?
        .rows_affected();
        if inserted == 0 {
            return Ok(false);
        }
        self.start_rules(alarm, person, layer).await?;
        Ok(true)
    }

    /// Sends what's due right away and schedules the rest of a person's
    /// rules for the alarm's level.
    pub(super) async fn start_rules(
        &self,
        alarm: &AlarmRow,
        person: &str,
        layer: usize,
    ) -> Result<()> {
        let rules: Vec<_> = db::rules(&self.db, person)
            .await?
            .into_iter()
            .filter(|r| r.level == alarm.level())
            .collect();
        if rules.is_empty() {
            let name = self.names(&[person.to_string()]).await?.join("");
            return self
                .event(
                    alarm.id,
                    &Actor::default(),
                    "no_rules",
                    None,
                    None,
                    json!({ "text": format!("{name} has no notification rules for {}", alarm.level().code()) }),
                )
                .await;
        }
        for r in rules {
            if r.delay_minutes <= 0 {
                self.deliver(alarm, person, r.channel, layer as i64).await?;
            } else {
                self.schedule(
                    Some(alarm.id),
                    "rule",
                    layer as i64,
                    self.now() + r.delay_minutes * MINUTE,
                    Some(json!({ "person": person, "channel": r.channel.as_str() })),
                )
                .await?;
            }
        }
        Ok(())
    }

    /// A delayed rule is due: send it unless the alarm is acknowledged.
    pub(super) async fn rule_due(
        &self,
        alarm: &AlarmRow,
        layer: i64,
        data: &serde_json::Value,
    ) -> Result<()> {
        if alarm.state() != AlarmState::Triggered || alarm.held {
            return Ok(());
        }
        let person = data["person"].as_str().unwrap_or_default();
        let Some(channel) = data["channel"].as_str().and_then(Channel::parse) else {
            return Ok(());
        };
        self.deliver(alarm, person, channel, layer).await?;
        self.check_told(alarm.id).await
    }

    /// Back to Triggered: everyone reached so far starts their rules again
    /// from the beginning, and later layers follow with fresh timers.
    pub(super) async fn restart_rules(&self, alarm: &AlarmRow) -> Result<()> {
        for (person, layer) in db::alarm_people(&self.db, alarm.id).await? {
            self.start_rules(alarm, &person, layer as usize).await?;
        }
        self.schedule_layers_after(alarm, alarm.current_layer.max(1) as usize)
            .await?;
        self.check_told(alarm.id).await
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

    pub(super) fn list_names(names: &[String]) -> String {
        match names.len() {
            0 => String::new(),
            1 => names[0].clone(),
            n => format!("{} and {}", names[..n - 1].join(", "), names[n - 1]),
        }
    }
}
