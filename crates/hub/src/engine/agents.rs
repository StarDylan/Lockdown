//! Desktop agents (Phase 3): what each computer is shown, what it reports,
//! and acks from its sheets.

use super::*;
use lockdown_protocol::AgentPresence;

impl Engine {
    /// Every active alarm as this person's computer shows it (D25).
    pub async fn agent_alarms(&self, person: &str) -> Result<Vec<AgentAlarm>> {
        let mut out = vec![];
        for a in db::active_alarms(&self.db).await? {
            out.push(self.agent_alarm(&a, person).await?);
        }
        Ok(out)
    }

    /// A computer connected (`Some`), reported a change, or went away
    /// (`None`). If that changes who is at a computer, Follow re-checks
    /// unacked alarms once it has held for the settle time (safety rule 4).
    pub async fn agent_presence(
        &self,
        device: &str,
        conn: u64,
        presence: Option<AgentPresence>,
    ) -> Result<()> {
        let before = self.agents.presence(device);
        let changed = match presence {
            Some(p) => self.agents.set_presence(device, p),
            None => self.agents.disconnect(device, conn),
        };
        let after = self.agents.presence(device);
        // Online without input and offline both count as "not in use".
        let in_use = |p: Option<AgentPresence>| p.is_some_and(|p| p.in_use);
        if changed && (in_use(before) != in_use(after) || before.is_some() != after.is_some()) {
            let _g = self.lock.lock().await;
            self.schedule(
                None,
                "follow",
                0,
                self.now() + SETTLE,
                Some(json!({
                    "device": device,
                    "online": after.is_some(),
                    "in_use": in_use(after),
                })),
            )
            .await?;
        }
        Ok(())
    }

    /// Whether a computer still says what a Follow timer recorded.
    pub(super) fn agent_still(&self, d: &serde_json::Value) -> bool {
        let device = d["device"].as_str().unwrap_or_default();
        let now = self.agents.presence(device);
        now.is_some() == d["online"].as_bool().unwrap_or(false)
            && now.is_some_and(|p| p.in_use) == d["in_use"].as_bool().unwrap_or(false)
    }

    /// "I understand." or Acknowledge on a computer's sheet.
    pub async fn agent_ack(
        &self,
        device: &db::DeviceRow,
        alarm_id: i64,
        note: Option<String>,
    ) -> Result<()> {
        self.act(
            alarm_id,
            Action::Ack { note },
            &Actor {
                person: Some(device.person_id.clone()),
                device: Some(device.id.clone()),
                via: Some(device.name.clone()),
            },
        )
        .await
    }
}
