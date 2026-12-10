//! The engine: the only writer of incidents and alerts (architecture.md).
//! Writes are serialised by one lock and made in a transaction, and every
//! change is broadcast so the SSE stream (and later the agents and Home
//! Assistant) can follow.

mod actions;
mod close;
mod event;
mod ingest;

pub use actions::Manual;
pub use event::{Event, IngestError, IngestResult, Link, Outcome};

use crate::db::Person;
use crate::model::Status;
use crate::time::{Clock, Millis};
use anyhow::Result;
use sqlx::{Sqlite, SqlitePool, Transaction};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex};

/// Something about this incident changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Change {
    pub incident: i64,
}

/// Who did something, for the timeline.
#[derive(Debug, Clone)]
pub enum Actor {
    Person(Person),
    /// A source, through an integration (named) or with no integration.
    Source(String),
}

impl Actor {
    fn person_id(&self) -> Option<i64> {
        match self {
            Actor::Person(p) => Some(p.id),
            Actor::Source(_) => None,
        }
    }
    fn name(&self) -> &str {
        match self {
            Actor::Person(p) => &p.name,
            Actor::Source(s) => s,
        }
    }
}

pub struct Engine {
    pub db: SqlitePool,
    pub clock: Arc<dyn Clock>,
    /// How people reach the hub, for links in API responses.
    pub public_url: String,
    changes: broadcast::Sender<Change>,
    write: Mutex<()>,
}

type Tx<'a> = Transaction<'a, Sqlite>;

impl Engine {
    pub fn new(db: SqlitePool, clock: Arc<dyn Clock>, public_url: &str) -> Self {
        Engine {
            db,
            clock,
            public_url: public_url.trim_end_matches('/').to_string(),
            changes: broadcast::channel(256).0,
            write: Mutex::new(()),
        }
    }

    pub fn now(&self) -> Millis {
        self.clock.now()
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Change> {
        self.changes.subscribe()
    }

    pub fn incident_url(&self, number: i64) -> String {
        format!("{}/incidents/{number}", self.public_url)
    }

    fn announce(&self, incidents: impl IntoIterator<Item = i64>) {
        for incident in incidents {
            let _ = self.changes.send(Change { incident });
        }
    }
}

/// Adds a line to an incident's timeline.
async fn log(
    tx: &mut Tx<'_>,
    incident: i64,
    at: Millis,
    kind: &str,
    person: Option<i64>,
    text: &str,
    detail: Option<&str>,
) -> Result<()> {
    sqlx::query(
        "INSERT INTO log_entries (incident, at, kind, person_id, text, detail) VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(incident)
    .bind(at)
    .bind(kind)
    .bind(person)
    .bind(text)
    .bind(detail.filter(|d| !d.is_empty()))
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// Moves an incident to a new status, with the bookkeeping each one needs.
/// Resolving also resolves the incident's alerts that are still triggered.
async fn set_status(
    tx: &mut Tx<'_>,
    number: i64,
    to: Status,
    by: &Actor,
    at: Millis,
) -> Result<()> {
    match to {
        Status::Acknowledged => {
            sqlx::query(
                "UPDATE incidents SET status = 'acknowledged', acknowledged_at = ?, acknowledged_by = ?
                 WHERE number = ?",
            )
            .bind(at)
            .bind(by.person_id())
            .bind(number)
            .execute(&mut **tx)
            .await?;
        }
        Status::Triggered => {
            sqlx::query(
                "UPDATE incidents SET status = 'triggered', acknowledged_at = NULL, acknowledged_by = NULL
                 WHERE number = ?",
            )
            .bind(number)
            .execute(&mut **tx)
            .await?;
        }
        Status::Resolved => {
            sqlx::query(
                "UPDATE incidents SET status = 'resolved', resolved_at = ? WHERE number = ?",
            )
            .bind(at)
            .bind(number)
            .execute(&mut **tx)
            .await?;
            sqlx::query(
                "UPDATE alerts SET status = 'resolved', resolved_at = ?
                 WHERE incident = ? AND status = 'triggered'",
            )
            .bind(at)
            .bind(number)
            .execute(&mut **tx)
            .await?;
        }
    }
    Ok(())
}

/// The incident's status inside the transaction, if it exists.
async fn status_of(tx: &mut Tx<'_>, number: i64) -> Result<Option<Status>> {
    let s: Option<String> = sqlx::query_scalar("SELECT status FROM incidents WHERE number = ?")
        .bind(number)
        .fetch_optional(&mut **tx)
        .await?;
    Ok(s.as_deref().and_then(Status::parse))
}

/// Records a person's note on an incident and shows it in the list.
async fn note(tx: &mut Tx<'_>, number: i64, at: Millis, by: &Actor, text: &str) -> Result<()> {
    log(tx, number, at, "note", by.person_id(), text, None).await?;
    sqlx::query("UPDATE incidents SET last_note = ? WHERE number = ?")
        .bind(text)
        .bind(number)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
