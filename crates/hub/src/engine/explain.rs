//! What the page needs: allowed actions, confirmation-sheet text, test pushes.

use super::*;

/// One action a person can take on an alarm, for the page's buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ActionKind {
    Ack,
    Unack,
    Snooze,
    EscalateNow,
    AllClear,
    Reopen,
}

impl ActionKind {
    pub const ALL: [ActionKind; 6] = [
        ActionKind::Ack,
        ActionKind::Unack,
        ActionKind::Snooze,
        ActionKind::EscalateNow,
        ActionKind::AllClear,
        ActionKind::Reopen,
    ];
    /// The URL segment.
    pub fn slug(self) -> &'static str {
        match self {
            ActionKind::Ack => "ack",
            ActionKind::Unack => "unack",
            ActionKind::Snooze => "snooze",
            ActionKind::EscalateNow => "escalate",
            ActionKind::AllClear => "all-clear",
            ActionKind::Reopen => "reopen",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ActionKind::Ack => "Ack",
            ActionKind::Unack => "Mark as triggered",
            ActionKind::Snooze => "Snooze",
            ActionKind::EscalateNow => "Escalate now",
            ActionKind::AllClear => "All clear",
            ActionKind::Reopen => "Reopen",
        }
    }
    /// Ack and All clear are the main path; the rest live under More.
    pub fn is_primary(self) -> bool {
        matches!(self, ActionKind::Ack | ActionKind::AllClear)
    }
    pub fn from_slug(s: &str) -> Option<ActionKind> {
        ActionKind::ALL.into_iter().find(|a| a.slug() == s)
    }
}

impl Engine {
    /// Which actions `person` can take on this alarm now, main path first.
    pub async fn allowed_actions(&self, alarm: &AlarmRow, person: &str) -> Result<Vec<ActionKind>> {
        let acked: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM alarm_acks WHERE alarm_id = ? AND person_id = ?",
        )
        .bind(alarm.id)
        .bind(person)
        .fetch_one(&self.db)
        .await?;
        let mut v = vec![];
        match alarm.state() {
            AlarmState::Triggered | AlarmState::Acknowledged => {
                if acked == 0 {
                    v.push(ActionKind::Ack);
                }
                v.push(ActionKind::AllClear);
                if alarm.state() == AlarmState::Acknowledged {
                    v.push(ActionKind::Unack);
                    v.push(ActionKind::Snooze);
                }
                let layers = self.policy(&alarm.policy).await?.layers.len();
                if (alarm.current_layer as usize) < layers {
                    v.push(ActionKind::EscalateNow);
                }
            }
            AlarmState::Resolved => {
                if alarm.resolved_by.as_deref() == Some("all_clear")
                    && (alarm.source_firing || alarm.is_drill)
                {
                    v.push(ActionKind::Reopen);
                }
            }
        }
        Ok(v)
    }

    pub async fn next_layer_due(&self, alarm_id: i64) -> Result<Option<(i64, Millis)>> {
        Ok(sqlx::query_as(
            "SELECT step, due_at FROM timers WHERE alarm_id = ? AND kind = 'layer' ORDER BY due_at LIMIT 1",
        )
        .bind(alarm_id)
        .fetch_optional(&self.db)
        .await?)
    }

    /// What an action will do, in plain words, for its confirmation sheet
    /// (`alarm-lifecycle.md` § Actions).
    pub async fn explain(&self, alarm: &AlarmRow, action: ActionKind) -> Result<Vec<String>> {
        let policy = self.policy(&alarm.policy).await?;
        let notified = self.names(&self.notified(alarm.id).await?).await?;
        let mut out = vec![];
        match action {
            ActionKind::Ack => {
                out.push("Everyone's remaining notifications for it stop, and later layers are cancelled.".into());
                if alarm.kind == "event" {
                    out.push("This alarm is an event, so the acknowledgement ends it.".into());
                }
            }
            ActionKind::Unack => {
                out.push("Every acknowledgement is cleared.".into());
                if !notified.is_empty() {
                    out.push(format!(
                        "{} start their notification rules again from the beginning.",
                        Self::list_names(&notified)
                    ));
                }
                if (alarm.current_layer as usize) < policy.layers.len() {
                    out.push("Later layers run again if nobody acknowledges in time.".into());
                }
            }
            ActionKind::Snooze => {
                out.push("It stays acknowledged until the time you choose, then becomes Triggered again and notifications start over.".into());
            }
            ActionKind::EscalateNow => {
                let next = alarm.current_layer as usize + 1;
                if let Some(layer) = policy.layers.get(next - 1) {
                    let people = db::people(&self.db).await?;
                    let ctx = escalation::AlarmCtx {
                        person: alarm.person.as_deref(),
                        backup: alarm.backup.as_deref(),
                    };
                    let who = self
                        .names(&escalation::resolve(layer, &ctx, &people))
                        .await?;
                    out.push(format!(
                        "Layer {next} runs now and reaches {}.",
                        Self::list_names(&who)
                    ));
                }
            }
            ActionKind::AllClear => {
                out.push(
                    "The alarm is resolved everywhere: screens clear and the lights go back."
                        .into(),
                );
                if !alarm.is_drill && !alarm.is_from_api() {
                    out.push("Grafana silences this alert until its source recovers.".into());
                }
            }
            ActionKind::Reopen => {
                out.push(if alarm.is_from_api() {
                    "The alarm starts again from layer 1.".into()
                } else {
                    "The Grafana silence is removed and the alarm starts again from layer 1.".into()
                });
            }
        }
        Ok(out)
    }

    /// A quiet test push to one person's phone, from the People page.
    pub async fn test_push(&self, person: &PersonRow) -> Result<()> {
        let service = person
            .ha_notify_service
            .clone()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("{} has no notify service", person.name))?;
        self.notifier
            .push(&PushMessage {
                notify_service: service,
                person_id: person.id.clone(),
                alarm_id: 0,
                level: Level::Low,
                kind: PushKind::Test,
                title: "Lockdown test".into(),
                message: format!(
                    "Pushes reach {}'s phone. Sent at {}.",
                    person.name,
                    clock_time(self.now())
                ),
                url: format!("{}/", self.config.public_url),
                is_drill: true,
            })
            .await
    }
}
