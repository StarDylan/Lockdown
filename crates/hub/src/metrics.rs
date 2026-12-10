//! `/metrics` in the Prometheus text format (V17): the heartbeat and open
//! incidents by status and urgency.

use anyhow::Result;
use sqlx::SqlitePool;
use std::fmt::Write;

pub async fn render(pool: &SqlitePool) -> Result<String> {
    let rows: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT status, urgency, COUNT(*) FROM incidents WHERE status != 'resolved' GROUP BY status, urgency",
    )
    .fetch_all(pool)
    .await?;
    let mut out = String::from(
        "# HELP lockdown_hub_up 1 while the hub is running.\n# TYPE lockdown_hub_up gauge\nlockdown_hub_up 1\n\
         # HELP lockdown_incidents_open Open incidents by status and urgency.\n# TYPE lockdown_incidents_open gauge\n",
    );
    for status in ["triggered", "acknowledged"] {
        for urgency in ["high", "low"] {
            let n = rows
                .iter()
                .find(|r| r.0 == status && r.1 == urgency)
                .map(|r| r.2)
                .unwrap_or(0);
            let _ = writeln!(
                out,
                "lockdown_incidents_open{{status=\"{status}\",urgency=\"{urgency}\"}} {n}"
            );
        }
    }
    Ok(out)
}
