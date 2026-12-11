//! Adding, editing and deleting notification rules (notifications.md).
//! The person page edits them in place (V50): `?inline=1` answers with just
//! the form, which htmx puts in the list; without JavaScript the same form
//! is a page of its own.

use super::auth::Layout;
use super::people::load;
use super::rule_parse::parse;
use super::{not_found, render, St, User, WebResult};
use crate::db::{self, ContactMethod, Person, RuleFields};
use crate::model::{MethodKind, Signal, Urgency};
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

/// One choice in the rule form's "Send to" list.
struct Target {
    value: String,
    label: String,
    kind: MethodKind,
}

/// The rule form's values, shared by its page and its inline version.
struct RuleView {
    p: Person,
    rule_id: Option<i64>,
    /// Makes element IDs unique when several forms share a page.
    key: String,
    levels: [Urgency; 3],
    urgency: &'static str,
    delay: i64,
    target: String,
    style: String,
    repeat: i64,
    /// Signal, its two phrases, and "", "yes" or "no".
    conditions: Vec<(&'static str, &'static str, &'static str, &'static str)>,
    has_conditions: bool,
    targets: Vec<Target>,
    kinds: [MethodKind; 4],
    error: Option<String>,
}

#[derive(Template)]
#[template(path = "rule_form.html")]
struct RulePage {
    l: Layout,
    v: RuleView,
}

#[derive(Template)]
#[template(path = "_rule_inline.html")]
struct RuleInline {
    v: RuleView,
}

#[derive(Deserialize)]
pub struct RuleQuery {
    urgency: Option<String>,
    inline: Option<String>,
}

fn targets(methods: &[ContactMethod]) -> Vec<Target> {
    let mut out: Vec<Target> = methods
        .iter()
        .map(|m| Target {
            value: format!("method:{}", m.id),
            label: format!("{} ({})", m.name, m.kind().label()),
            kind: m.kind(),
        })
        .collect();
    out.extend(MethodKind::ALL.iter().map(|k| Target {
        value: format!("every:{}", k.as_str()),
        label: k.every().into(),
        kind: *k,
    }));
    out
}

async fn rule_page(
    s: &super::AppState,
    u: &User,
    p: Person,
    rule_id: Option<i64>,
    f: &RuleFields,
    error: Option<String>,
    inline: bool,
) -> WebResult<Response> {
    let methods = db::contact_methods(&s.engine.db, p.id).await?;
    let target = match f.contact_method_id {
        Some(id) => format!("method:{id}"),
        None => format!("every:{}", f.kind.as_str()),
    };
    let conditions = Signal::ALL
        .iter()
        .map(|sig| {
            let set = f.conditions.iter().find(|c| c.signal == *sig);
            let v = match set {
                Some(c) if c.want => "yes",
                Some(_) => "no",
                None => "",
            };
            (sig.as_str(), sig.phrase(true), sig.phrase(false), v)
        })
        .collect();
    let title = if rule_id.is_some() {
        "Edit rule"
    } else {
        "Add a notification rule"
    };
    let l = u.layout("people", format!("{title} for {}", p.name));
    let v = RuleView {
        key: rule_id.map_or_else(
            || format!("new-{}", f.urgency.as_str()),
            |id| id.to_string(),
        ),
        p,
        rule_id,
        levels: Urgency::ALL,
        urgency: f.urgency.as_str(),
        delay: f.delay_min,
        target,
        style: f.style.clone(),
        repeat: f.repeat_min,
        conditions,
        has_conditions: !f.conditions.is_empty(),
        targets: targets(&methods),
        kinds: MethodKind::ALL,
        error,
    };
    Ok(if inline {
        render(&RuleInline { v })
    } else {
        render(&RulePage { l, v })
    })
}

pub async fn rule_new(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    Query(q): Query<RuleQuery>,
) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    let f = RuleFields {
        urgency: q
            .urgency
            .as_deref()
            .and_then(Urgency::parse)
            .unwrap_or(Urgency::Emergency),
        delay_min: 0,
        contact_method_id: None,
        kind: MethodKind::Push,
        style: "critical".into(),
        repeat_min: 0,
        conditions: vec![],
    };
    rule_page(&s, &u, p, None, &f, None, q.inline.is_some()).await
}

pub async fn rule_edit(
    State(s): St,
    u: User,
    Path((id, rid)): Path<(i64, i64)>,
    Query(q): Query<RuleQuery>,
) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    let r = db::rule(&s.engine.db, rid)
        .await?
        .filter(|r| r.person_id == id)
        .ok_or_else(|| not_found("such rule"))?;
    let f = RuleFields {
        urgency: r.urgency(),
        delay_min: r.delay_min,
        contact_method_id: r.contact_method_id,
        kind: r.kind(),
        style: r.style.clone(),
        repeat_min: r.repeat_min,
        conditions: r.conditions(),
    };
    rule_page(&s, &u, p, Some(rid), &f, None, q.inline.is_some()).await
}

pub async fn rule_create(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    body: Bytes,
) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    match parse(&s, id, &body).await? {
        Ok(f) => {
            db::create_rule(&s.engine.db, id, &f, s.engine.now()).await?;
            Ok(Redirect::to(&format!("/people/{id}")).into_response())
        }
        Err((f, e)) => rule_page(&s, &u, p, None, &f, Some(e), false).await,
    }
}

pub async fn rule_save(
    State(s): St,
    u: User,
    Path((id, rid)): Path<(i64, i64)>,
    body: Bytes,
) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    if db::rule(&s.engine.db, rid)
        .await?
        .is_none_or(|r| r.person_id != id)
    {
        return Err(not_found("such rule"));
    }
    match parse(&s, id, &body).await? {
        Ok(f) => {
            db::update_rule(&s.engine.db, rid, &f).await?;
            Ok(Redirect::to(&format!("/people/{id}")).into_response())
        }
        Err((f, e)) => rule_page(&s, &u, p, Some(rid), &f, Some(e), false).await,
    }
}

pub async fn rule_delete(
    State(s): St,
    u: User,
    Path((id, rid)): Path<(i64, i64)>,
) -> WebResult<Response> {
    load(&s, &u, id, true).await?;
    if db::rule(&s.engine.db, rid)
        .await?
        .is_none_or(|r| r.person_id != id)
    {
        return Err(not_found("such rule"));
    }
    db::delete_rule(&s.engine.db, rid).await?;
    Ok(Redirect::to(&format!("/people/{id}")).into_response())
}
