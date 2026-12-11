//! The Incidents page (ui.md): tiles, filters, the list and bulk actions.

use super::auth::Layout;
use super::view::IncidentRow;
use super::{bad_request, form_values, render, St, User, WebResult};
use crate::db::{self, IncidentFilter, Service};
use crate::model::{Status, Urgency};
use crate::time::{DAY, HOUR};
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

const PAGE: i64 = 50;

/// The filters, as they appear in the URL.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Filters {
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub urgency: String,
    #[serde(default)]
    pub service: String,
    #[serde(default)]
    pub since: String,
    /// `mine` for "Assigned to me"; anything else is everyone's.
    #[serde(default)]
    pub who: String,
    #[serde(default)]
    pub page: Option<i64>,
    #[serde(default)]
    pub partial: Option<String>,
}

impl Filters {
    fn status(&self) -> &str {
        if self.status.is_empty() {
            "open"
        } else {
            &self.status
        }
    }
    fn urgency(&self) -> &str {
        if self.urgency.is_empty() {
            "any"
        } else {
            &self.urgency
        }
    }
    fn who(&self) -> &str {
        if self.who == "mine" {
            "mine"
        } else {
            "all"
        }
    }
    fn since(&self) -> &str {
        if self.since.is_empty() {
            "7d"
        } else {
            &self.since
        }
    }
    /// This page's URL with one filter changed (and back to page 1).
    pub fn with(&self, key: &str, value: &str) -> String {
        let mut pairs = [
            ("who", self.who()),
            ("status", self.status()),
            ("urgency", self.urgency()),
            ("service", self.service.as_str()),
            ("since", self.since()),
        ];
        for p in pairs.iter_mut() {
            if p.0 == key {
                p.1 = value;
            }
        }
        let q: Vec<String> = pairs
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        format!("/incidents?{}", q.join("&"))
    }
    /// This page's URL at a given page.
    pub fn at_page(&self, page: i64) -> String {
        let base = self.with("", "");
        if page > 1 {
            format!("{base}&page={page}")
        } else {
            base
        }
    }
    fn page(&self) -> i64 {
        self.page.unwrap_or(1).max(1)
    }
    fn to_db(&self, now: i64, me: i64) -> IncidentFilter {
        let statuses = match self.status() {
            "any" => vec![],
            "open" => vec![Status::Triggered, Status::Acknowledged],
            s => Status::parse(s).into_iter().collect(),
        };
        let since = match self.since() {
            "24h" => Some(now - 24 * HOUR),
            "30d" => Some(now - 30 * DAY),
            "all" => None,
            _ => Some(now - 7 * DAY),
        };
        IncidentFilter {
            statuses,
            urgency: Urgency::parse(self.urgency()),
            service: self.service.parse().ok(),
            since,
            assigned_to: (self.who() == "mine").then_some(me),
            limit: PAGE + 1,
            offset: (self.page() - 1) * PAGE,
        }
    }
}

#[derive(Template)]
#[template(path = "incidents.html")]
struct ListPage {
    l: Layout,
    is_admin: bool,
    f: Filters,
    counts: db::Counts,
    rows: Vec<IncidentRow>,
    services: Vec<Service>,
    more: bool,
    page: i64,
    updated: String,
}

#[derive(Template)]
#[template(path = "_incident_table.html")]
struct TablePart {
    f: Filters,
    /// Admins can delete incidents (V55).
    is_admin: bool,
    rows: Vec<IncidentRow>,
    more: bool,
    page: i64,
    updated: String,
}

pub async fn list(State(s): St, u: User, Query(f): Query<Filters>) -> WebResult<Response> {
    let now = s.engine.now();
    let mut found = db::incidents(&s.engine.db, &f.to_db(now, u.person.id)).await?;
    let more = found.len() as i64 > PAGE;
    found.truncate(PAGE as usize);
    let rows = IncidentRow::many(&s.engine.db, &found, now).await?;
    let (page, updated) = (f.page(), crate::time::clock_time(now));
    if f.partial.is_some() {
        return Ok(render(&TablePart {
            f,
            is_admin: u.person.is_admin,
            rows,
            more,
            page,
            updated,
        }));
    }
    let services = db::services(&s.engine.db).await?;
    Ok(render(&ListPage {
        is_admin: u.person.is_admin,
        l: u.layout("incidents", "Incidents"),
        counts: db::counts(&s.engine.db, now - 7 * DAY, u.person.id).await?,
        f,
        rows,
        services,
        more,
        page,
        updated,
    }))
}

/// Acknowledge or resolve the ticked incidents, or open the sheet for an
/// action that needs choices.
pub async fn bulk(State(s): St, u: User, body: Bytes) -> WebResult<Response> {
    let numbers: Vec<i64> = form_values(&body, "n")
        .iter()
        .filter_map(|n| n.parse().ok())
        .collect();
    let action = form_values(&body, "action").pop().unwrap_or_default();
    let back = form_values(&body, "back")
        .pop()
        .filter(|b| b.starts_with("/incidents"))
        .unwrap_or_else(|| "/incidents".into());
    let by = u.actor();
    match action.as_str() {
        "acknowledge" => s.engine.acknowledge(&numbers, &by, "").await?,
        "resolve" => s.engine.resolve(&numbers, &by, "").await?,
        // These need choices first: show the sheet for the ticked incidents.
        "reassign" | "snooze" | "merge" | "escalate" | "delete" => {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            for n in &numbers {
                q.append_pair("n", &n.to_string());
            }
            q.append_pair("back", &back);
            let to = format!("/incidents/act/{action}?{}", q.finish());
            return Ok(Redirect::to(&to).into_response());
        }
        other => return Err(bad_request(format!("Unknown action {other:?}."))),
    };
    Ok(Redirect::to(&back).into_response())
}
