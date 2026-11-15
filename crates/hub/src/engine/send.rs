//! Sending one notification, and who an alarm has reached.

use super::*;

impl Engine {
    pub(super) fn push_text(&self, alarm: &AlarmRow, kind: &PushKind) -> (String, String) {
        let level = alarm.level();
        let drill = if alarm.is_drill { "DRILL · " } else { "" };
        let title = match (kind, level) {
            (_, Level::Emergency) => format!("{drill}CODE RED · {}", alarm.title),
            _ => format!("{drill}{} · {}", level.code(), alarm.title),
        };
        let ann: Labels = serde_json::from_str(&alarm.annotations_json).unwrap_or_default();
        let detail = ann
            .get("description")
            .filter(|d| !d.is_empty())
            .cloned()
            .unwrap_or_else(|| level.to_string());
        let now = self.now();
        let message = match kind {
            _ if now - alarm.fired_at > SINCE_AFTER => format!(
                "{detail} · since {} ({} ago)",
                clock_time(alarm.fired_at),
                human_duration(now - alarm.fired_at)
            ),
            _ => format!("{detail} · {}", clock_time(alarm.fired_at)),
        };
        (title, message)
    }

    /// Sends one notification to a person, as one of their rules says.
    pub(super) async fn deliver(
        &self,
        alarm: &AlarmRow,
        person: &str,
        channel: Channel,
        layer: i64,
    ) -> Result<()> {
        self.deliver_once(alarm, person, channel, layer, true)
            .await
            .map(|_| ())
    }

    /// Sends one notification to a person: a push to their phone, or the
    /// alert on every computer of theirs that's online. Returns whether
    /// any of it got through. A failure is written down unless
    /// `log_failure` is off (the every-minute retries).
    pub(super) async fn deliver_once(
        &self,
        alarm: &AlarmRow,
        person: &str,
        channel: Channel,
        layer: i64,
        log_failure: bool,
    ) -> Result<bool> {
        let Some(p) = db::person(&self.db, person).await? else {
            return Ok(false);
        };
        match channel {
            Channel::Phone => {
                let first: i64 = sqlx::query_scalar(
                    "SELECT COUNT(*) FROM deliveries WHERE alarm_id = ? AND person_id = ? AND channel = 'phone'",
                )
                .bind(alarm.id)
                .bind(person)
                .fetch_one(&self.db)
                .await?;
                let kind = if first == 0 {
                    PushKind::Alert
                } else {
                    PushKind::Repeat
                };
                let result = match p.ha_notify_service.as_deref().filter(|s| !s.is_empty()) {
                    Some(service) => {
                        let (title, message) = self.push_text(alarm, &kind);
                        self.notifier
                            .push(&PushMessage {
                                notify_service: service.to_string(),
                                person_id: p.id.clone(),
                                alarm_id: alarm.id,
                                level: alarm.level(),
                                kind: kind.clone(),
                                title,
                                message,
                                url: format!("{}/alarms/{}", self.config.public_url, alarm.id),
                                is_drill: alarm.is_drill,
                            })
                            .await
                    }
                    None => Err(anyhow!("{} has no phone set up", p.name)),
                };
                let dkind = if kind == PushKind::Alert {
                    "push"
                } else {
                    "repeat"
                };
                self.record(alarm, &p, None, "phone", layer, dkind, result, log_failure)
                    .await
            }
            Channel::Desktop => {
                let devices: Vec<String> =
                    sqlx::query_scalar("SELECT id FROM devices WHERE person_id = ? ORDER BY id")
                        .bind(person)
                        .fetch_all(&self.db)
                        .await?;
                let online: Vec<&String> = devices
                    .iter()
                    .filter(|d| self.agents.presence(d).is_some())
                    .collect();
                if online.is_empty() {
                    let why = if devices.is_empty() {
                        "no computer linked"
                    } else {
                        "no computer online"
                    };
                    let r = Err(anyhow!(why));
                    return self
                        .record(alarm, &p, None, "desktop", layer, "desktop", r, log_failure)
                        .await;
                }
                let a = self.agent_alarm(alarm, person).await?;
                let mut any = false;
                for d in online {
                    let r = self.agents.send(d, HubMessage::Alert { alarm: a.clone() });
                    let device = Some(d.clone());
                    any |= self
                        .record(
                            alarm,
                            &p,
                            device,
                            "desktop",
                            layer,
                            "desktop",
                            r,
                            log_failure,
                        )
                        .await?;
                }
                Ok(any)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn record(
        &self,
        alarm: &AlarmRow,
        person: &PersonRow,
        device: Option<String>,
        channel: &str,
        layer: i64,
        kind: &str,
        result: Result<()>,
        log_failure: bool,
    ) -> Result<bool> {
        let (outcome, error) = match &result {
            Ok(()) => ("sent", None),
            Err(_) if !log_failure => return Ok(false),
            Err(e) => {
                tracing::warn!(alarm = alarm.id, person = %person.id, channel, "delivery failed: {e:#}");
                ("failed", Some(format!("{e:#}")))
            }
        };
        sqlx::query(
            "INSERT INTO deliveries (alarm_id, person_id, device_id, channel, layer, level, kind, sent_at, outcome, error)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(alarm.id)
        .bind(&person.id)
        .bind(device)
        .bind(channel)
        .bind(layer)
        .bind(alarm.level)
        .bind(kind)
        .bind(self.now())
        .bind(outcome)
        .bind(error)
        .execute(&self.db)
        .await?;
        Ok(result.is_ok())
    }

    pub(super) async fn agent_alarm(&self, alarm: &AlarmRow, person: &str) -> Result<AgentAlarm> {
        let acked: Option<i64> = sqlx::query_scalar(
            "SELECT acked_at FROM alarm_acks WHERE alarm_id = ? AND person_id = ?",
        )
        .bind(alarm.id)
        .bind(person)
        .fetch_optional(&self.db)
        .await?;
        Ok(AgentAlarm {
            id: alarm.id,
            title: alarm.title.clone(),
            level: alarm.level(),
            state: alarm.state(),
            is_drill: alarm.is_drill,
            acked_by_me: acked.is_some(),
            my_ack_at: acked,
            held: alarm.held,
            fired_at: alarm.fired_at,
        })
    }

    /// Everyone the alarm has reached.
    pub(super) async fn notified(&self, alarm_id: i64) -> Result<Vec<String>> {
        Ok(db::alarm_people(&self.db, alarm_id)
            .await?
            .into_iter()
            .map(|(p, _)| p)
            .collect())
    }
}
