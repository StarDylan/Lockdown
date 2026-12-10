//! Adding, editing and deleting notification rules (notifications.md).

use super::auth::Layout;
use super::people::load;
use super::{bad_request, form_values, not_found, render, St, User, WebResult};
use crate::db::{self, ContactMethod, Person, RuleFields};
use crate::model::{Condition, MethodKind, Signal, Urgency};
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

#[derive(Template)]
#[template(path = "rule_form.html")]
struct RulePage {
    l: Layout,
    p: Person,
    rule_id: Option<i64>,
    urgency: &'static str,
    delay: i64,
    target: String,
    style: String,
    repeat: i64,
    /// Signal, its two phrases, and "", "yes" or "no".
    conditions: Vec<(&'static str, &'static str, &'static str, &'static str)>,
    targets: Vec<Target>,
    kinds: [MethodKind; 4],
    error: Option<String>,
}

#[derive(Deserialize)]
pub struct RuleQuery {
    urgency: Option<String>,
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
    Ok(render(&RulePage {
        l: u.layout("people", format!("{title} for {}", p.name)),
        p,
        rule_id,
        urgency: f.urgency.as_str(),
        delay: f.delay_min,
        target,
        style: f.style.clone(),
        repeat: f.repeat_min,
        conditions,
        targets: targets(&methods),
        kinds: MethodKind::ALL,
        error,
    }))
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
            .unwrap_or(Urgency::High),
        delay_min: 0,
        contact_method_id: None,
        kind: MethodKind::Push,
        style: "critical".into(),
        repeat_min: 0,
        conditions: vec![],
    };
    rule_page(&s, &u, p, None, &f, None).await
}

pub async fn rule_edit(
    State(s): St,
    u: User,
    Path((id, rid)): Path<(i64, i64)>,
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
    rule_page(&s, &u, p, Some(rid), &f, None).await
}

/// Reads the rule form; the style falls back to the method's first one.
async fn parse(
    s: &super::AppState,
    person: i64,
    body: &[u8],
) -> WebResult<Result<RuleFields, (RuleFields, String)>> {
    let one = |k: &str| form_values(body, k).pop().unwrap_or_default();
    let (method, kind) = match one("target").split_once(':') {
        Some(("method", id)) => {
            let m = db::contact_method(&s.engine.db, id.parse().unwrap_or(0))
                .await?
                .filter(|m| m.person_id == person)
                .ok_or_else(|| bad_request("That contact method isn't this person's."))?;
            (Some(m.id), m.kind())
        }
        Some(("every", k)) => (None, MethodKind::parse(k).unwrap_or(MethodKind::Push)),
        _ => (None, MethodKind::Push),
    };
    let style = Some(one(&format!("style_{}", kind.as_str())))
        .filter(|st| kind.has_style(st))
        .unwrap_or_else(|| kind.styles()[0].0.to_string());
    let conditions = Signal::ALL
        .iter()
        .filter_map(|sig| match one(&format!("if_{}", sig.as_str())).as_str() {
            "yes" => Some(Condition {
                signal: *sig,
                want: true,
            }),
            "no" => Some(Condition {
                signal: *sig,
                want: false,
            }),
            _ => None,
        })
        .collect();
    let num = |k: &str| one(k).trim().parse::<i64>();
    let f = RuleFields {
        urgency: Urgency::parse(&one("urgency")).unwrap_or(Urgency::High),
        delay_min: num("delay").unwrap_or(-1),
        contact_method_id: method,
        kind,
        style,
        repeat_min: if one("repeats").is_empty() {
            0
        } else {
            num("repeat").unwrap_or(-1)
        },
        conditions,
    };
    let error = if !(0..=1440).contains(&f.delay_min) {
        Some("When is 0 to 1440 minutes after being assigned.")
    } else if !(0..=1440).contains(&f.repeat_min)
        || (!one("repeats").is_empty() && f.repeat_min < 1)
    {
        Some("Repeats are every 1 to 1440 minutes.")
    } else {
        None
    };
    Ok(match error {
        Some(e) => Err((f, e.into())),
        None => Ok(f),
    })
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
        Err((f, e)) => rule_page(&s, &u, p, None, &f, Some(e)).await,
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
        Err((f, e)) => rule_page(&s, &u, p, Some(rid), &f, Some(e)).await,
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
