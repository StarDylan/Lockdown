//! Events from sources: dedup, grouping, and urgency (model.md).

use super::close::{close, raise};
use super::delete::INSERT_INCIDENT;
use super::escalate::{auto_resolve_timer, begin, routing};
use super::event::{result, Event, IngestError, IngestResult, Outcome};
use super::outside::NoticeEvent;
use super::{log, Actor, Engine, Tx};
use crate::db::{self, Integration, Service};
use crate::model::{Action, Severity, Urgency};
use crate::time::Millis;

impl Engine {
    /// Handles one event for a service, through an integration if it came
    /// through one.
    pub async fn ingest(
        &self,
        service: &Service,
        integration: Option<&Integration>,
        ev: Event,
    ) -> Result<IngestResult, IngestError> {
        let source = integration
            .map(|i| i.name.clone())
            .or_else(|| ev.source.clone())
            .unwrap_or_else(|| "API".into());
        let actor = Actor::Source(source);
        let _w = self.write.lock().await;
        let now = self.now();
        if let Some(i) = integration.filter(|i| i.heartbeat_only) {
            db::touch_integration(&self.db, i.id, now).await?;
            let dedup = ev.dedup.unwrap_or_default();
            return Ok(result(Outcome::Heartbeat, &dedup, None, None));
        }
        let mut tx = self.db.begin().await?;
        let r = match ev.action {
            Action::Trigger => trigger(&mut tx, service, integration, &actor, ev, now).await?,
            Action::Acknowledge | Action::Resolve => {
                let Some(dedup) = ev.dedup.as_deref().filter(|d| !d.trim().is_empty()) else {
                    let verb = if ev.action == Action::Resolve {
                        "resolve"
                    } else {
                        "acknowledge"
                    };
                    return Err(IngestError::Invalid(format!(
                        "dedup is required to {verb} an alert"
                    )));
                };
                close(&mut tx, service, &actor, ev.action, dedup.trim(), now).await?
            }
        };
        if let Some(i) = integration {
            db::touch_integration(&mut *tx, i.id, now).await?;
        }
        tx.commit().await?;
        drop(_w);
        self.announce(r.incident);
        self.kick();
        if let Some(n) = r.incident {
            let closed = match r.result {
                Outcome::Acknowledged => Some(NoticeEvent::Acknowledged),
                Outcome::Resolved if self.is_resolved(n).await? => Some(NoticeEvent::Resolved),
                _ => None,
            };
            if let Some(e) = closed {
                self.follow_up(&[(n, e)]).await?;
            }
            if closed == Some(NoticeEvent::Resolved) {
                self.tell_resolved(&[n], None).await?;
            }
        }
        Ok(r)
    }

    async fn is_resolved(&self, n: i64) -> anyhow::Result<bool> {
        Ok(db::incident(&self.db, n)
            .await?
            .is_some_and(|i| i.status() == crate::model::Status::Resolved))
    }
}

/// The event's own urgency, then its severity through the fixed mapping,
/// then the service default (model.md, V44).
fn classify(service: &Service, ev: &Event) -> Urgency {
    ev.urgency
        .or(ev.severity.map(Severity::urgency))
        .unwrap_or(service.urgency())
}

fn why(ev: &Event, urgency: Urgency) -> String {
    let level = urgency.label();
    match (ev.urgency.is_some(), ev.severity) {
        (true, _) => format!("Urgency from the event: {level}."),
        (false, Some(s)) => format!("Severity {} → {level}.", s.as_str()),
        (false, None) => format!("The service's default urgency: {level}."),
    }
}

async fn trigger(
    tx: &mut Tx<'_>,
    service: &Service,
    integration: Option<&Integration>,
    actor: &Actor,
    ev: Event,
    now: Millis,
) -> Result<IngestResult, IngestError> {
    let title = ev.title.as_deref().map(str::trim).unwrap_or_default();
    if title.is_empty() {
        return Err(IngestError::Invalid(
            "title is required to trigger an alert".into(),
        ));
    }
    let title: String = title.chars().take(1024).collect();
    let dedup = match ev.dedup.as_deref().map(str::trim) {
        Some(d) if !d.is_empty() => d.chars().take(255).collect(),
        _ => format!("auto-{}", &db::random_token()[..16]),
    };
    let details = ev.details.to_string();
    let links = serde_json::to_string(&ev.links).unwrap_or_else(|_| "[]".into());
    let severity = ev.severity.map(Severity::as_str);
    let urgency = classify(service, &ev);

    if let Some(a) = db::open_alert(&mut **tx, service.id, &dedup).await? {
        sqlx::query(
            "UPDATE alerts SET event_count = event_count + 1, last_event_at = ?, title = ?,
               severity = COALESCE(?, severity), details_json = ?, links_json = ? WHERE id = ?",
        )
        .bind(now)
        .bind(&title)
        .bind(severity)
        .bind(&details)
        .bind(&links)
        .bind(a.id)
        .execute(&mut **tx)
        .await?;
        if a.title != title {
            let text = format!("Alert updated: {title}");
            log(
                tx,
                a.incident,
                now,
                "alert_updated",
                None,
                &text,
                Some(&format!("Was: {}", a.title)),
            )
            .await?;
        }
        if let Some(r) = routing(tx, a.incident).await? {
            auto_resolve_timer(tx, &r, now).await?;
        }
        return Ok(result(
            Outcome::Updated,
            &dedup,
            Some(a.id),
            Some(a.incident),
        ));
    }

    if let Some(w) = db::active_window(&mut **tx, service.id, now).await? {
        sqlx::query(
            "INSERT INTO suppressed_alerts (service_id, integration_id, window_id, dedup_key, title,
               source, severity, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(service.id)
        .bind(integration.map(|i| i.id))
        .bind(w)
        .bind(&dedup)
        .bind(&title)
        .bind(ev.source.as_deref().unwrap_or(actor.name()))
        .bind(severity)
        .bind(now)
        .execute(&mut **tx)
        .await?;
        return Ok(IngestResult {
            reason: Some("the service is in a maintenance window"),
            ..result(Outcome::Suppressed, &dedup, None, None)
        });
    }

    let window = service.group_window_min * 60_000;
    let group_into: Option<i64> = if window > 0 {
        sqlx::query_scalar(
            "SELECT number FROM incidents WHERE service_id = ? AND status != 'resolved'
               AND created_at >= ? ORDER BY created_at DESC LIMIT 1",
        )
        .bind(service.id)
        .bind(now - window)
        .fetch_optional(&mut **tx)
        .await?
    } else {
        None
    };

    let via = integration.map(|i| i.name.as_str()).unwrap_or(actor.name());
    let (number, outcome) = match group_into {
        Some(n) => {
            let text = format!("Alert added from {via}: {title}");
            log(
                tx,
                n,
                now,
                "alert_added",
                None,
                &text,
                Some(&why(&ev, urgency)),
            )
            .await?;
            raise(tx, n, urgency, now).await?;
            if let Some(r) = routing(tx, n).await? {
                auto_resolve_timer(tx, &r, now).await?;
            }
            (n, Outcome::Grouped)
        }
        None => {
            let n = sqlx::query(INSERT_INCIDENT)
                .bind(service.id)
                .bind(&title)
                .bind(urgency.as_str())
                .bind(now)
                .execute(&mut **tx)
                .await?
                .last_insert_rowid();
            let text = match integration {
                Some(_) => format!(
                    "Triggered through the {via} integration on {}",
                    service.name
                ),
                None => format!("Triggered by {via} on {}", service.name),
            };
            log(
                tx,
                n,
                now,
                "triggered",
                None,
                &text,
                Some(&why(&ev, urgency)),
            )
            .await?;
            (n, Outcome::Created)
        }
    };
    let source = ev.source.clone().unwrap_or_else(|| via.to_string());
    let alert = sqlx::query(
        "INSERT INTO alerts (incident, service_id, integration_id, dedup_key, title, source, severity,
           details_json, links_json, status, created_at, last_event_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 'triggered', ?, ?)",
    )
    .bind(number)
    .bind(service.id)
    .bind(integration.map(|i| i.id))
    .bind(&dedup)
    .bind(&title)
    .bind(source)
    .bind(severity)
    .bind(&details)
    .bind(&links)
    .bind(now)
    .bind(now)
    .execute(&mut **tx)
    .await?
    .last_insert_rowid();
    if outcome == Outcome::Created {
        begin(tx, number, now).await?;
    }
    Ok(IngestResult {
        urgency: Some(urgency),
        ..result(outcome, &dedup, Some(alert), Some(number))
    })
}
