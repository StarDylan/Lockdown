//! One event from a source, and what became of it (api.md, model.md).

use crate::model::{Action, Priority, Severity, Urgency};
use serde::Serialize;
use serde_json::Value;

/// One event, already parsed from either API shape (api.md).
#[derive(Debug, Clone)]
pub struct Event {
    pub action: Action,
    pub dedup: Option<String>,
    pub title: Option<String>,
    pub urgency: Option<Urgency>,
    pub priority: Option<Priority>,
    pub severity: Option<Severity>,
    pub details: Value,
    pub links: Vec<Link>,
    pub source: Option<String>,
}

impl Event {
    pub fn trigger(title: &str) -> Event {
        Event {
            action: Action::Trigger,
            dedup: None,
            title: Some(title.into()),
            urgency: None,
            priority: None,
            severity: None,
            details: Value::Null,
            links: vec![],
            source: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Link {
    pub href: String,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Created,
    Grouped,
    Updated,
    Acknowledged,
    Resolved,
    Ignored,
    /// Recorded during a maintenance window; no incident (V21).
    Suppressed,
}

#[derive(Debug, Clone, Serialize)]
pub struct IngestResult {
    pub result: Outcome,
    pub dedup: String,
    pub alert: Option<i64>,
    pub incident: Option<i64>,
    pub urgency: Option<Urgency>,
    pub priority: Option<Priority>,
    /// Why nothing happened, for `ignored`.
    pub reason: Option<&'static str>,
}

#[derive(Debug)]
pub enum IngestError {
    /// The event is missing something; the text is for the sender.
    Invalid(String),
    Internal(anyhow::Error),
}

impl From<anyhow::Error> for IngestError {
    fn from(e: anyhow::Error) -> Self {
        IngestError::Internal(e)
    }
}
impl From<sqlx::Error> for IngestError {
    fn from(e: sqlx::Error) -> Self {
        IngestError::Internal(e.into())
    }
}

pub(super) fn result(
    r: Outcome,
    dedup: &str,
    alert: Option<i64>,
    incident: Option<i64>,
) -> IngestResult {
    IngestResult {
        result: r,
        dedup: dedup.into(),
        alert,
        incident,
        urgency: None,
        priority: None,
        reason: None,
    }
}

pub(super) fn ignored(dedup: &str, reason: &'static str) -> IngestResult {
    IngestResult {
        reason: Some(reason),
        ..result(Outcome::Ignored, dedup, None, None)
    }
}
