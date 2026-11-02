//! `/metrics` in the Prometheus text format, for VictoriaMetrics to scrape:
//! the hub heartbeat and alarm counts. Presence isn't here: it comes from
//! Home Assistant, and what the desktop agents report is published to HA
//! over MQTT (D48).

use crate::db;
use crate::engine::Engine;
use anyhow::Result;
use lockdown_protocol::Level;
use std::fmt::Write;

fn gauge(out: &mut String, name: &str, help: &str) {
    let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} gauge");
}

pub async fn render(engine: &Engine) -> Result<String> {
    let mut out = String::new();
    gauge(&mut out, "lockdown_hub_up", "1 while the hub is running.");
    out.push_str("lockdown_hub_up 1\n");

    let active = db::active_alarms(&engine.db).await?;
    gauge(
        &mut out,
        "lockdown_alarms_active",
        "Active alarms by level and state.",
    );
    for level in Level::ALL {
        for state in ["triggered", "acknowledged"] {
            let n = active
                .iter()
                .filter(|a| a.level == i64::from(level.number()) && a.state == state)
                .count();
            let _ = writeln!(
                out,
                "lockdown_alarms_active{{level=\"{}\",state=\"{state}\"}} {n}",
                level.label()
            );
        }
    }
    Ok(out)
}
