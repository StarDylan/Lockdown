//! What the page needs: allowed actions, confirmation-sheet text, routes, test pushes.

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
    Note,
}

impl ActionKind {
    pub const ALL: [ActionKind; 7] = [
        ActionKind::Ack,
        ActionKind::Unack,
        ActionKind::Snooze,
        ActionKind::EscalateNow,
        ActionKind::AllClear,
        ActionKind::Reopen,
        ActionKind::Note,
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
            ActionKind::Note => "note",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ActionKind::Ack => "Acknowledge",
            ActionKind::Unack => "Mark as triggered",
            ActionKind::Snooze => "Snooze",
            ActionKind::EscalateNow => "Escalate now",
            ActionKind::AllClear => "All clear",
            ActionKind::Reopen => "Reopen",
            ActionKind::Note => "Add note",
        }
    }
    pub fn from_slug(s: &str) -> Option<ActionKind> {
        ActionKind::ALL.into_iter().find(|a| a.slug() == s)
    }
}

/// A route as the Routes page shows it.
#[derive(Debug, Clone)]
pub struct RouteView {
    pub def: RouteDef,
    /// Read from Grafana's policy tree (otherwise the built-in fallback).
    pub from_grafana: bool,
}

impl Engine {
    /// Routes read from Grafana, or the built-in ones if none were read.
    pub fn routes_list(&self) -> Vec<RouteView> {
        let map = self.routes.read().unwrap();
        if map.is_empty() {
            return builtin_routes()
                .into_iter()
                .map(|def| RouteView {
                    def,
                    from_grafana: false,
                })
                .collect();
        }
        let mut v: Vec<RouteView> = map
            .values()
            .cloned()
            .map(|def| RouteView {
                def,
                from_grafana: true,
            })
            .collect();
        v.sort_by(|a, b| a.def.name.cmp(&b.def.name));
        v
    }

    pub async fn chain_name(&self, slug: &str) -> String {
        self.chain(slug)
            .await
            .map(|c| c.name)
            .unwrap_or_else(|_| slug.to_string())
    }

    /// Which actions `person` can take on this alarm now.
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
                if alarm.state() == AlarmState::Acknowledged {
                    v.push(ActionKind::Unack);
                    v.push(ActionKind::Snooze);
                }
                if (alarm.current_step as usize) < self.route(&alarm.route).steps.len() {
                    v.push(ActionKind::EscalateNow);
                }
                v.push(ActionKind::AllClear);
            }
            AlarmState::Resolved => {
                if alarm.resolved_by.as_deref() == Some("all_clear") && alarm.source_firing {
                    v.push(ActionKind::Reopen);
                }
            }
        }
        v.push(ActionKind::Note);
        Ok(v)
    }

    pub async fn next_step_due(&self, alarm_id: i64) -> Result<Option<(i64, Millis)>> {
        Ok(sqlx::query_as(
            "SELECT step, due_at FROM timers WHERE alarm_id = ? AND kind = 'step' ORDER BY due_at LIMIT 1",
        )
        .bind(alarm_id)
        .fetch_optional(&self.db)
        .await?)
    }

    pub(super) fn list_names(names: &[String]) -> String {
        match names.len() {
            0 => String::new(),
            1 => names[0].clone(),
            n => format!("{} and {}", names[..n - 1].join(", "), names[n - 1]),
        }
    }

    /// What an action will do, in plain words, for its confirmation sheet
    /// (`alarm-lifecycle.md` § Confirmation sheets).
    pub async fn explain(
        &self,
        alarm: &AlarmRow,
        action: ActionKind,
        person: &str,
    ) -> Result<Vec<String>> {
        let route = self.route(&alarm.route);
        let mut out = vec![];
        let others: Vec<String> = self
            .unacked_recipients(alarm.id)
            .await?
            .into_iter()
            .filter(|p| p != person)
            .collect();
        let others = self.names(&others).await?;
        let notified = self.names(&self.notified(alarm.id).await?).await?;
        match action {
            ActionKind::Ack => {
                out.push("Your repeats stop, on every device of yours.".into());
                if alarm.state() == AlarmState::Triggered {
                    if let Some((step, due)) = self.next_step_due(alarm.id).await? {
                        let chain = route
                            .steps
                            .get(step as usize - 1)
                            .map(|s| s.chain_slug.clone())
                            .unwrap_or_default();
                        out.push(format!(
                            "Step {step} ({}, due at {}) is cancelled.",
                            self.chain_name(&chain).await,
                            clock_time(due)
                        ));
                    }
                }
                if alarm.kind == "event" {
                    out.push("This alarm is an event, so your acknowledgement ends it.".into());
                } else if !others.is_empty() {
                    out.push(format!(
                        "{} {} getting repeats until they acknowledge.",
                        Self::list_names(&others),
                        if others.len() == 1 { "keeps" } else { "keep" }
                    ));
                }
            }
            ActionKind::Unack => {
                out.push("Every acknowledgement is cleared and full alerts come back.".into());
                if !notified.is_empty() {
                    out.push(format!(
                        "Repeats resume for {}.",
                        Self::list_names(&notified)
                    ));
                }
                let next = alarm.current_step as usize + 1;
                if let (Some(cur), Some(n)) = (
                    route.steps.get(alarm.current_step.max(1) as usize - 1),
                    route.steps.get(next - 1),
                ) {
                    out.push(format!(
                        "Escalation continues with fresh timers: step {next} ({}) at {}.",
                        self.chain_name(&n.chain_slug).await,
                        clock_time(self.now() + (n.delay - cur.delay).max(0))
                    ));
                }
            }
            ActionKind::Snooze => {
                out.push("It stays acknowledged until the time you choose, then becomes Triggered again and alerts return.".into());
            }
            ActionKind::EscalateNow => {
                let next = alarm.current_step as usize + 1;
                if let Some(s) = route.steps.get(next - 1) {
                    let chain = self.chain(&s.chain_slug).await?;
                    let r = self
                        .preview(
                            &chain,
                            &AlarmCtx {
                                level: alarm.level(),
                                person: alarm.person.clone(),
                                backup: alarm.backup.clone(),
                            },
                        )
                        .await?;
                    let who = self.names(&r.people()).await?;
                    out.push(format!(
                        "Step {next} ({}) runs now{}.",
                        chain.name,
                        if who.is_empty() {
                            String::new()
                        } else {
                            format!(" and reaches {}", Self::list_names(&who))
                        }
                    ));
                }
            }
            ActionKind::AllClear => {
                out.push(
                    "The alarm is resolved everywhere: screens clear and the lights go back."
                        .into(),
                );
                if !notified.is_empty() {
                    out.push(format!(
                        "Its alerts are removed from the phones of {}; no new push is sent.",
                        Self::list_names(&notified)
                    ));
                }
                if !alarm.is_drill {
                    out.push("Grafana silences this alert until its source recovers, so it won't fire again meanwhile.".into());
                }
            }
            ActionKind::Reopen => {
                out.push(
                    "The Grafana silence is removed and the alarm starts again from step 1.".into(),
                );
            }
            ActionKind::Note => {
                out.push("Adds your note to the timeline. Nothing else changes.".into())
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
                level: Level::Notice,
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
