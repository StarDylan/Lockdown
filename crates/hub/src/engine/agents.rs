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
    /// (`None`).
    pub async fn agent_presence(
        &self,
        device: &str,
        conn: u64,
        presence: Option<AgentPresence>,
    ) -> Result<()> {
        match presence {
            Some(p) => self.agents.set_presence(device, p),
            None => self.agents.disconnect(device, conn),
        };
        Ok(())
    }

    /// "I understand." or Acknowledge on a computer's sheet.
    pub async fn agent_ack(&self, device: &db::DeviceRow, alarm_id: i64) -> Result<()> {
        self.act(
            alarm_id,
            Action::Ack,
            &Actor {
                person: Some(device.person_id.clone()),
                device: Some(device.id.clone()),
                via: Some(device.name.clone()),
            },
        )
        .await
    }
}
