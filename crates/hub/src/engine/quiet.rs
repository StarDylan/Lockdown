//! Quiet hours for hub-run steps, repeats and Follow (P22). Grafana owns
//! the mute timings; the hub reads them and holds deliveries below Level 5
//! until the timing ends. Level 5 is never held (safety rule 1).

use super::*;
use crate::quiet::Timings;

impl Engine {
    /// Replaces the mute timings read from Grafana.
    pub fn set_timings(&self, timings: Timings) {
        *self.timings.write().unwrap() = timings;
    }

    /// If quiet hours hold this alarm's step right now, when they end.
    pub(super) fn quiet_until(&self, alarm: &AlarmRow, step: usize) -> Option<Millis> {
        if alarm.level() >= Level::Emergency || step == 0 {
            return None;
        }
        let route = self.route(&alarm.route);
        let def = route.steps.get(step - 1)?;
        def.quiet
            .quiet_until(&self.timings.read().unwrap(), self.now())
    }

    /// Puts a held delivery on the timeline.
    pub(super) async fn note_quiet(
        &self,
        alarm: &AlarmRow,
        what: &str,
        until: Millis,
    ) -> Result<()> {
        self.event(
            alarm.id,
            &Actor::default(),
            "quiet",
            None,
            None,
            json!({
                "until": until,
                "text": format!("Quiet hours: {what} held until {}", clock_time(until)),
            }),
        )
        .await
    }
}
