//! Sending one delivery, repeats, and who has been notified.

use super::*;

impl Engine {
    pub(super) fn push_text(&self, alarm: &AlarmRow, kind: &PushKind) -> (String, String) {
        let level = alarm.level();
        let drill = if alarm.is_drill { "DRILL · " } else { "" };
        let title = match (kind, level) {
            (PushKind::AllClear, _) => format!("{drill}All clear · {}", alarm.title),
            (_, Level::Emergency) => format!("{drill}CODE RED · {}", alarm.title),
            _ => format!("{drill}{}", alarm.title),
        };
        let ann: Labels = serde_json::from_str(&alarm.annotations_json).unwrap_or_default();
        let detail = ann
            .get("description")
            .filter(|d| !d.is_empty())
            .cloned()
            .unwrap_or_else(|| level.to_string());
        let now = self.now();
        let message = match kind {
            PushKind::AllClear => format!("Resolved at {}", clock_time(now)),
            _ if now - alarm.fired_at > SETTLE => format!(
                "{detail} · since {} ({} ago)",
                clock_time(alarm.fired_at),
                human_duration(now - alarm.fired_at)
            ),
            _ => format!("{detail} · {}", clock_time(alarm.fired_at)),
        };
        (title, message)
    }

    pub(super) async fn send(
        &self,
        alarm: &AlarmRow,
        person: &PersonRow,
        ep: &Endpoint,
        step: i64,
        kind: PushKind,
    ) -> Result<()> {
        let (channel, device, result, dkind) = match ep {
            Endpoint::Phone { .. } => {
                let Some(service) = &person.ha_notify_service else {
                    return Ok(());
                };
                let (title, message) = self.push_text(alarm, &kind);
                let msg = PushMessage {
                    notify_service: service.clone(),
                    person_id: person.id.clone(),
                    alarm_id: alarm.id,
                    level: alarm.level(),
                    kind: kind.clone(),
                    title,
                    message,
                    url: format!("{}/alarms/{}", self.config.public_url, alarm.id),
                    is_drill: alarm.is_drill,
                };
                let dkind = match kind {
                    PushKind::Alert => "push",
                    PushKind::Repeat => "repeat",
                    PushKind::AllClear => "all_clear",
                    PushKind::Test => "test",
                };
                ("phone", None, self.notifier.push(&msg).await, dkind)
            }
            Endpoint::Desktop { device, .. } => {
                let a = self.agent_alarm(alarm, &person.id).await?;
                (
                    "desktop",
                    Some(device.clone()),
                    self.notifier.desktop_alert(device, &a).await,
                    "desktop",
                )
            }
        };
        let (outcome, error) = match &result {
            Ok(()) => ("sent", None),
            Err(e) => {
                tracing::warn!(alarm = alarm.id, person = %person.id, "delivery failed: {e:#}");
                ("failed", Some(format!("{e:#}")))
            }
        };
        sqlx::query(
            "INSERT INTO deliveries (alarm_id, person_id, device_id, channel, step, level, kind, sent_at, outcome, error)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(alarm.id)
        .bind(&person.id)
        .bind(device)
        .bind(channel)
        .bind(step)
        .bind(alarm.level)
        .bind(dkind)
        .bind(self.now())
        .bind(outcome)
        .bind(error)
        .execute(&self.db)
        .await?;
        Ok(())
    }

    pub(super) async fn agent_alarm(&self, alarm: &AlarmRow, person: &str) -> Result<AgentAlarm> {
        let acked: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM alarm_acks WHERE alarm_id = ? AND person_id = ?",
        )
        .bind(alarm.id)
        .bind(person)
        .fetch_one(&self.db)
        .await?;
        Ok(AgentAlarm {
            id: alarm.id,
            title: alarm.title.clone(),
            level: alarm.level(),
            state: alarm.state(),
            is_drill: alarm.is_drill,
            acked_by_me: acked > 0,
            fired_at: alarm.fired_at,
        })
    }

    /// People who were alerted and haven't acked.
    pub(super) async fn unacked_recipients(&self, alarm_id: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT d.person_id FROM deliveries d
             WHERE d.alarm_id = ? AND d.kind IN ('push', 'desktop')
               AND NOT EXISTS (SELECT 1 FROM alarm_acks k WHERE k.alarm_id = d.alarm_id AND k.person_id = d.person_id)
             ORDER BY d.person_id",
        )
        .bind(alarm_id)
        .fetch_all(&self.db)
        .await?)
    }

    pub(super) async fn notified(&self, alarm_id: i64) -> Result<Vec<String>> {
        Ok(sqlx::query_scalar(
            "SELECT DISTINCT person_id FROM deliveries WHERE alarm_id = ? AND kind IN ('push', 'desktop')
             ORDER BY person_id",
        )
        .bind(alarm_id)
        .fetch_all(&self.db)
        .await?)
    }

    pub(super) async fn repeat(&self, alarm: &AlarmRow) -> Result<()> {
        let recipients = self.unacked_recipients(alarm.id).await?;
        if recipients.is_empty() {
            return Ok(());
        }
        if let Some(until) = self.quiet_until(alarm, alarm.current_step as usize) {
            self.schedule(Some(alarm.id), "repeat", 0, until, None)
                .await?;
            return self.note_quiet(alarm, "repeats", until).await;
        }
        let people = db::people(&self.db).await?;
        for id in &recipients {
            if let Some(p) = people.iter().find(|p| &p.id == id) {
                let ep = Endpoint::Phone { person: id.clone() };
                self.send(alarm, p, &ep, alarm.current_step, PushKind::Repeat)
                    .await?;
            }
        }
        if let Some(interval) = alarm.repeat_interval_ms.filter(|i| *i > 0) {
            self.schedule(Some(alarm.id), "repeat", 0, self.now() + interval, None)
                .await?;
        }
        Ok(())
    }
}
