//! `/metrics` in the Prometheus text format (V17): the heartbeat and open
//! incidents by status and urgency, connected computers, and when the last
//! backup worked.

use anyhow::Result;
use sqlx::SqlitePool;
use std::fmt::Write;

pub async fn render(pool: &SqlitePool, agents_online: usize) -> Result<String> {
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
        for urgency in ["emergency", "urgent", "low"] {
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
    let _ = writeln!(
        out,
        "# HELP lockdown_agents_connected Desktop agents connected now.\n# TYPE lockdown_agents_connected gauge\nlockdown_agents_connected {agents_online}"
    );
    if let Some(at) = crate::backup::last_success(pool).await? {
        let _ = writeln!(
            out,
            "# HELP lockdown_backup_last_success_timestamp_seconds When the last nightly backup was written.\n\
             # TYPE lockdown_backup_last_success_timestamp_seconds gauge\n\
             lockdown_backup_last_success_timestamp_seconds {}",
            at / 1000
        );
    }
    Ok(out)
}
