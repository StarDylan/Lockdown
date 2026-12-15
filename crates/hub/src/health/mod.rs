//! The hourly health check (install.md, "Health check", V60). When
//! `LOCKDOWN_HEARTBEAT_URL` is set, the hub checks itself every hour and
//! calls the URL with `state=complete`, or `state=fail` and a `message`
//! saying what's wrong: Cronitor's telemetry API, which other monitors
//! accept too. A monitor that stops hearing from the hub alerts on its own,
//! so a hub that's down is caught as well.
//!
//! Something is wrong when an integration that's expected to send
//! something every so often has gone quiet (V61), or a notification failed
//! in the last hour.

use crate::db;
use crate::engine::Engine;
use crate::time::{Millis, HOUR, MINUTE};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How often the hub reports, and how far back failed notifications count.
pub const EVERY: Millis = HOUR;
/// The first report waits this long after start, so Home Assistant and the
/// agents can connect.
const FIRST_AFTER: Millis = MINUTE;
/// The longest message sent: Cronitor keeps 2,000 characters.
const MAX_MESSAGE: usize = 2000;

/// The URL to report to, and how the last report went, for the
/// Integrations page.
#[derive(Default)]
pub struct Heartbeat {
    pub url: Option<String>,
    pub last: Mutex<Option<Report>>,
}

#[derive(Debug, Clone)]
pub struct Report {
    pub at: Millis,
    pub problems: Vec<String>,
    /// Why the URL couldn't be called, if it couldn't.
    pub error: Option<String>,
}

impl Heartbeat {
    pub fn new(url: Option<String>) -> Heartbeat {
        Heartbeat {
            url,
            last: Mutex::default(),
        }
    }
    /// Where reports go, without the path that holds the monitor's key.
    pub fn host(&self) -> Option<String> {
        let url = url::Url::parse(self.url.as_deref()?).ok()?;
        url.host_str().map(str::to_string)
    }
    pub fn last(&self) -> Option<Report> {
        self.last.lock().unwrap().clone()
    }
}

/// Everything that's wrong now, one sentence each.
pub async fn problems(engine: &Engine) -> anyhow::Result<Vec<String>> {
    let db = &engine.db;
    let now = engine.now();
    let mut out = vec![];
    let services = db::services(db).await?;
    for i in db::integrations(db, None).await? {
        let Some(quiet) = i.overdue(now) else {
            continue;
        };
        let service = services
            .iter()
            .find(|s| s.id == i.service_id)
            .map_or("", |s| s.name.as_str());
        let sent = match i.last_event_at {
            Some(_) => "has sent nothing",
            None => "hasn't sent anything",
        };
        out.push(format!(
            "{} on {service} {sent} for {}; it should send something every {}.",
            i.name,
            hours(quiet),
            hours(i.expect_every_hours * HOUR),
        ));
    }
    let failed = db::failed_since(db, now - EVERY).await?;
    if let Some(f) = failed.first() {
        let more = match failed.len() {
            1 => String::new(),
            2 => " (and 1 more)".into(),
            n => format!(" (and {} more)", n - 1),
        };
        let why = f.reason.as_deref().unwrap_or("").trim_end_matches('.');
        out.push(format!(
            "Couldn't notify {} by {} about #{}: {why}{more}.",
            f.person, f.label, f.incident
        ));
    }
    Ok(out)
}

/// "1 hour", "3 hours".
fn hours(ms: Millis) -> String {
    match ms / HOUR {
        1 => "1 hour".into(),
        h => format!("{h} hours"),
    }
}

/// The report's URL: the configured one with `state` and, when something
/// is wrong, `message` added to its query.
pub fn report_url(base: &str, problems: &[String]) -> anyhow::Result<String> {
    let mut url = url::Url::parse(base)?;
    {
        let mut q = url.query_pairs_mut();
        if problems.is_empty() {
            q.append_pair("state", "complete");
        } else {
            let message: String = problems.join(" ").chars().take(MAX_MESSAGE).collect();
            q.append_pair("state", "fail");
            q.append_pair("message", &message);
        }
    }
    Ok(url.into())
}

/// Checks and reports once, and keeps the result for the page.
pub async fn report(engine: &Engine, hb: &Heartbeat, client: &reqwest::Client) -> Report {
    let problems = match problems(engine).await {
        Ok(p) => p,
        Err(e) => vec![format!("The hub couldn't check itself: {e:#}.")],
    };
    let error = match &hb.url {
        Some(base) => call(client, base, &problems).await.err(),
        None => None,
    };
    if let Some(e) = &error {
        tracing::warn!("health check report failed: {e}");
    }
    let r = Report {
        at: engine.now(),
        problems,
        error,
    };
    *hb.last.lock().unwrap() = Some(r.clone());
    r
}

async fn call(client: &reqwest::Client, base: &str, problems: &[String]) -> Result<(), String> {
    let url = report_url(base, problems).map_err(|e| format!("the URL isn't valid: {e}"))?;
    let r = client.get(url).send().await.map_err(|e| e.to_string())?;
    match r.status() {
        s if s.is_success() => Ok(()),
        s => Err(format!("the monitor answered {s}")),
    }
}

/// The hub's hourly loop. Does nothing without a URL.
pub async fn run(engine: Arc<Engine>, hb: Arc<Heartbeat>) {
    if hb.url.is_none() {
        return;
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .user_agent("lockdown-hub")
        .build()
        .unwrap_or_default();
    tokio::time::sleep(Duration::from_millis(FIRST_AFTER as u64)).await;
    loop {
        report(&engine, &hb, &client).await;
        tokio::time::sleep(Duration::from_millis(EVERY as u64)).await;
    }
}

#[cfg(test)]
mod tests;
