//! `/metrics` in the Prometheus text format, for VictoriaMetrics to scrape
//! (presence for rules like "missed meeting", and the hub heartbeat).

use crate::db;
use crate::engine::Engine;
use anyhow::Result;
use lockdown_protocol::Level;
use std::fmt::Write;

fn escape(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

fn gauge(out: &mut String, name: &str, help: &str) {
    let _ = writeln!(out, "# HELP {name} {help}\n# TYPE {name} gauge");
}

fn b(v: Option<bool>) -> Option<u8> {
    v.map(u8::from)
}

pub async fn render(engine: &Engine) -> Result<String> {
    let mut out = String::new();
    gauge(&mut out, "lockdown_hub_up", "1 while the hub is running.");
    out.push_str("lockdown_hub_up 1\n");

    let people = db::people(&engine.db).await?;
    let devices: Vec<(String, String)> = sqlx::query_as("SELECT id, person_id FROM devices")
        .fetch_all(&engine.db)
        .await?;
    type Getter = fn(&crate::routing::Presence) -> Option<u8>;
    let series: [(&str, &str, Getter); 5] = [
        (
            "lockdown_presence_home",
            "1 if home, 0 if away. Missing when unknown.",
            |p| b(p.home),
        ),
        (
            "lockdown_presence_awake",
            "1 if awake (no Focus such as Sleep).",
            |p| b(p.awake),
        ),
        (
            "lockdown_presence_in_meeting",
            "1 if the person's calendar shows an event now.",
            |p| b(p.in_meeting),
        ),
        (
            "lockdown_presence_mic_active",
            "1 if a microphone is in use on the person's computer.",
            |p| b(p.mic_active),
        ),
        (
            "lockdown_presence_free",
            "1 if not in a meeting and not on a call.",
            |p| Some(u8::from(p.is_free())),
        ),
    ];
    for (name, help, get) in series {
        gauge(&mut out, name, help);
        for p in &people {
            if let Some(v) = get(&engine.presence.get(&p.id)) {
                let _ = writeln!(out, "{name}{{person=\"{}\"}} {v}", escape(&p.id));
            }
        }
    }
    gauge(
        &mut out,
        "lockdown_presence_at_computer",
        "1 if the person is using a computer with a connected agent.",
    );
    for p in &people {
        let at = devices
            .iter()
            .filter(|(_, owner)| owner == &p.id)
            .any(|(id, _)| engine.agents.presence(id).is_some_and(|a| a.in_use));
        let _ = writeln!(
            out,
            "lockdown_presence_at_computer{{person=\"{}\"}} {}",
            escape(&p.id),
            u8::from(at)
        );
    }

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
