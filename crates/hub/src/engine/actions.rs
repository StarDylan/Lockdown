//! What people do to incidents: acknowledge, un-acknowledge, resolve, add
//! notes, change urgency and priority, and open one by hand (model.md).

use super::escalate::begin;
use super::outside::NoticeEvent;
use super::status::set_status;
use super::{log, note, status_of, Actor, Engine, Tx};
use crate::db::{self, Service};
use crate::model::{Priority, Status, Urgency};
use crate::time::Millis;
use anyhow::{bail, Result};

/// An incident opened from the Incidents page: New Incident, or Start a drill.
#[derive(Debug, Clone)]
pub struct Manual {
    pub title: String,
    pub urgency: Urgency,
    pub priority: Option<Priority>,
    pub drill: bool,
}

impl Engine {
    /// Acknowledges every listed incident that's triggered. Returns how many changed.
    pub async fn acknowledge(&self, numbers: &[i64], by: &Actor, with_note: &str) -> Result<usize> {
        self.transition(
            numbers,
            by,
            with_note,
            |s| s == Status::Triggered,
            Status::Acknowledged,
            "acknowledged",
            "Acknowledged",
        )
        .await
    }

    /// "Mark as triggered": puts acknowledged incidents back to triggered.
    pub async fn unacknowledge(
        &self,
        numbers: &[i64],
        by: &Actor,
        with_note: &str,
    ) -> Result<usize> {
        self.transition(
            numbers,
            by,
            with_note,
            |s| s == Status::Acknowledged,
            Status::Triggered,
            "unacknowledged",
            "Marked as triggered",
        )
        .await
    }

    /// Resolves every listed incident that's open, and their alerts.
    pub async fn resolve(&self, numbers: &[i64], by: &Actor, with_note: &str) -> Result<usize> {
        self.transition(
            numbers,
            by,
            with_note,
            |s| s != Status::Resolved,
            Status::Resolved,
            "resolved",
            "Resolved",
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn transition(
        &self,
        numbers: &[i64],
        by: &Actor,
        with_note: &str,
        allowed: impl Fn(Status) -> bool,
        to: Status,
        kind: &str,
        verb: &str,
    ) -> Result<usize> {
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let mut changed = vec![];
        for &n in numbers {
            match status_of(&mut tx, n).await? {
                Some(s) if allowed(s) => {}
                _ => continue,
            }
            let text = format!("{verb} by {}", by.name());
            log(&mut tx, n, now, kind, by.person_id(), &text, None).await?;
            set_status(&mut tx, n, to, by, now).await?;
            if !with_note.trim().is_empty() {
                note(&mut tx, n, now, by, with_note.trim()).await?;
            }
            changed.push(n);
        }
        tx.commit().await?;
        drop(_w);
        self.announce(changed.iter().copied());
        self.kick();
        let event = match to {
            Status::Acknowledged => Some(NoticeEvent::Acknowledged),
            Status::Resolved => Some(NoticeEvent::Resolved),
            Status::Triggered => None,
        };
        if let Some(e) = event {
            let closed: Vec<_> = changed.iter().map(|&n| (n, e)).collect();
            self.follow_up(&closed).await?;
        }
        Ok(changed.len())
    }

    pub async fn add_note(&self, number: i64, by: &Actor, text: &str) -> Result<()> {
        let text = text.trim();
        if text.is_empty() {
            bail!("the note is empty");
        }
        let _w = self.write.lock().await;
        let mut tx = self.db.begin().await?;
        if status_of(&mut tx, number).await?.is_none() {
            bail!("there's no incident #{number}");
        }
        note(&mut tx, number, self.now(), by, text).await?;
        tx.commit().await?;
        self.announce([number]);
        Ok(())
    }

    pub async fn set_urgency(&self, number: i64, by: &Actor, urgency: Urgency) -> Result<()> {
        self.set_field(
            number,
            by,
            "urgency",
            Some(urgency.as_str().into()),
            &format!("Urgency changed to {} by {}", urgency.as_str(), by.name()),
        )
        .await
    }

    pub async fn set_priority(&self, number: i64, by: &Actor, p: Option<Priority>) -> Result<()> {
        let label = p.map(|p| p.label()).unwrap_or_else(|| "none".into());
        let text = format!("Priority changed to {label} by {}", by.name());
        self.set_field(
            number,
            by,
            "priority",
            p.map(|p| i64::from(p.0).to_string()),
            &text,
        )
        .await
    }

    async fn set_field(
        &self,
        number: i64,
        by: &Actor,
        field: &'static str,
        value: Option<String>,
        text: &str,
    ) -> Result<()> {
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        if status_of(&mut tx, number).await?.is_none() {
            bail!("there's no incident #{number}");
        }
        // `field` is one of two fixed column names, never user input.
        sqlx::query(&format!(
            "UPDATE incidents SET {field} = ? WHERE number = ?"
        ))
        .bind(value)
        .bind(number)
        .execute(&mut *tx)
        .await?;
        log(&mut tx, number, now, field, by.person_id(), text, None).await?;
        tx.commit().await?;
        self.announce([number]);
        Ok(())
    }

    /// Opens an incident by hand. Drills are titled "DRILL: …" (V15).
    pub async fn open_manual(&self, service: &Service, by: &Actor, m: Manual) -> Result<i64> {
        let mut title = m.title.trim().chars().take(1024).collect::<String>();
        if title.is_empty() {
            bail!("the incident needs a title");
        }
        if m.drill && !title.to_ascii_uppercase().starts_with("DRILL") {
            title = format!("DRILL: {title}");
        }
        let _w = self.write.lock().await;
        let now = self.now();
        let mut tx = self.db.begin().await?;
        let n = insert_manual(&mut tx, service, &title, &m, now).await?;
        let what = if m.drill { "Drill started" } else { "Opened" };
        let text = format!("{what} by {} on {}", by.name(), service.name);
        log(&mut tx, n, now, "triggered", by.person_id(), &text, None).await?;
        begin(&mut tx, n, now).await?;
        tx.commit().await?;
        drop(_w);
        self.announce([n]);
        self.kick();
        Ok(n)
    }
}

async fn insert_manual(
    tx: &mut Tx<'_>,
    service: &Service,
    title: &str,
    m: &Manual,
    now: Millis,
) -> Result<i64> {
    let n = sqlx::query(
        "INSERT INTO incidents (service_id, title, status, urgency, priority, is_drill, created_at)
         VALUES (?, ?, 'triggered', ?, ?, ?, ?)",
    )
    .bind(service.id)
    .bind(title)
    .bind(m.urgency.as_str())
    .bind(m.priority.map(|p| p.0))
    .bind(m.drill)
    .bind(now)
    .execute(&mut **tx)
    .await?
    .last_insert_rowid();
    let source = if m.drill { "drill" } else { "manual" };
    sqlx::query(
        "INSERT INTO alerts (incident, service_id, dedup_key, title, source, status, created_at, last_event_at)
         VALUES (?, ?, ?, ?, ?, 'triggered', ?, ?)",
    )
    .bind(n)
    .bind(service.id)
    .bind(format!("{source}-{n}-{}", &db::random_token()[..8]))
    .bind(title)
    .bind(source)
    .bind(now)
    .bind(now)
    .execute(&mut **tx)
    .await?;
    Ok(n)
}
