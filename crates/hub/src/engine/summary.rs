//! The summary of active alarms, for MQTT and the metrics.

use super::*;

impl Engine {
    /// The highest active level and count.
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
                    code: a.level().code(),
                    state: a.state.clone(),
                    drill: a.is_drill,
                })
                .collect(),
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    /// Highest level among active alarms: 1 P-low … 4 E, 0 if none.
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
    /// `E`, `P-high`, `P-medium` or `P-low`.
    pub code: &'static str,
    pub state: String,
    pub drill: bool,
}
