//! Escalation policies (D55): who an alarm goes to, layer by layer.
//! Everyone can look; admins edit. A Grafana rule picks one with its
//! `policy` label.

use super::policy_form::parse;
use super::{not_found, render, Layout, St, User, WebResult};
use crate::db;
use crate::escalation::{Layer, Policy, Target, DEFAULT_POLICY};
use askama::Template;
use axum::extract::{Path, RawForm, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde_json::json;

pub struct ListRow {
    pub slug: String,
    pub name: String,
    /// "Layer 1: Admins · after 10 min, layer 2: Everyone".
    pub summary: String,
}

#[derive(Template)]
#[template(path = "policies.html")]
struct ListPage {
    l: Layout,
    rows: Vec<ListRow>,
}

pub fn summary(p: &Policy, people: &[db::PersonRow]) -> String {
    let starts = p.starts();
    p.layers
        .iter()
        .zip(starts)
        .map(|(l, at)| {
            let who: Vec<String> = l.targets.iter().map(|t| t.describe(people)).collect();
            let when = if at == 0 {
                "right away".to_string()
            } else {
                format!("after {at} min")
            };
            format!("{when}: {}", who.join(", "))
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

pub async fn list(State(s): St, u: User) -> WebResult<Html<String>> {
    let people = db::people(&s.engine.db).await?;
    let rows = db::policies(&s.engine.db)
        .await?
        .into_iter()
        .map(|p| ListRow {
            summary: summary(&p, &people),
            slug: p.slug,
            name: p.name,
        })
        .collect();
    Ok(render(&ListPage {
        l: u.page("escalation", "Escalation"),
        rows,
    }))
}

pub struct LayerView {
    /// (code, name, checked) for every possible target.
    pub targets: Vec<(String, String, bool)>,
    pub after_minutes: i64,
}

#[derive(Template)]
#[template(path = "policy.html")]
struct EditPage {
    l: Layout,
    slug: String,
    name: String,
    layers: Vec<LayerView>,
    is_new: bool,
    can_delete: bool,
    message: Option<String>,
}

/// Every target a layer can pick.
fn choices(people: &[db::PersonRow]) -> Vec<Target> {
    let mut v = vec![
        Target::Everyone,
        Target::Role {
            role: "admin".into(),
        },
        Target::AlarmPerson,
        Target::Backup,
    ];
    v.extend(people.iter().map(|p| Target::Person { id: p.id.clone() }));
    v
}

async fn page(
    s: &super::AppState,
    u: &User,
    p: Policy,
    is_new: bool,
    message: Option<String>,
) -> WebResult<Html<String>> {
    let people = db::people(&s.engine.db).await?;
    let all = choices(&people);
    let layers = p
        .layers
        .iter()
        .map(|l| LayerView {
            targets: all
                .iter()
                .map(|t| (t.code(), t.describe(&people), l.targets.contains(t)))
                .collect(),
            after_minutes: l.after_minutes,
        })
        .collect();
    Ok(render(&EditPage {
        l: u.page(
            "escalation",
            if is_new {
                "New policy".into()
            } else {
                p.name.clone()
            },
        ),
        can_delete: !is_new && p.slug != DEFAULT_POLICY,
        slug: p.slug,
        name: p.name,
        layers,
        is_new,
        message,
    }))
}

pub async fn edit(State(s): St, u: User, Path(slug): Path<String>) -> WebResult<Html<String>> {
    let p = db::policy(&s.engine.db, &slug)
        .await?
        .ok_or_else(|| not_found("That policy"))?;
    page(&s, &u, p, false, None).await
}

pub async fn new_form(State(s): St, u: User) -> WebResult<Html<String>> {
    u.require_admin()?;
    let p = Policy {
        slug: String::new(),
        name: String::new(),
        layers: vec![Layer {
            targets: vec![Target::Everyone],
            after_minutes: 0,
        }],
    };
    page(&s, &u, p, true, None).await
}

async fn submit_inner(
    s: &super::AppState,
    u: &User,
    slug: &str,
    form: Vec<(String, String)>,
    is_new: bool,
) -> WebResult<Response> {
    u.require_admin()?;
    let (p, op) = parse(slug, &form);
    if op != "save" {
        return Ok(page(s, u, p, is_new, None).await?.into_response());
    }
    let problem = if p.name.is_empty() {
        Some("Give the policy a name.")
    } else if p.slug.is_empty() {
        Some("Give the policy a label value (letters, numbers and dashes).")
    } else if p.layers.iter().any(|l| l.targets.is_empty()) {
        Some("Every layer needs at least one target.")
    } else {
        None
    };
    if let Some(m) = problem {
        return Ok(page(s, u, p, is_new, Some(m.into())).await?.into_response());
    }
    if is_new && db::policy(&s.engine.db, &p.slug).await?.is_some() {
        let m = format!("There's already a policy called {}.", p.slug);
        return Ok(page(s, u, p, is_new, Some(m)).await?.into_response());
    }
    db::save_policy(&s.engine.db, &p, false).await?;
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        Some(&u.person.id),
        "policy",
        &p.slug,
        &json!({ "name": p.name, "layers": p.layers }),
    )
    .await?;
    Ok(Redirect::to("/escalation").into_response())
}

fn pairs(body: &[u8]) -> Vec<(String, String)> {
    url::form_urlencoded::parse(body).into_owned().collect()
}

pub async fn submit_new(State(s): St, u: User, RawForm(body): RawForm) -> WebResult<Response> {
    submit_inner(&s, &u, "", pairs(&body), true).await
}

pub async fn submit(
    State(s): St,
    u: User,
    Path(slug): Path<String>,
    RawForm(body): RawForm,
) -> WebResult<Response> {
    submit_inner(&s, &u, &slug, pairs(&body), false).await
}

pub async fn delete(State(s): St, u: User, Path(slug): Path<String>) -> WebResult<Response> {
    u.require_admin()?;
    db::delete_policy(&s.engine.db, &slug).await?;
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        Some(&u.person.id),
        "policy",
        &slug,
        &json!({ "deleted": true }),
    )
    .await?;
    Ok(Redirect::to("/escalation").into_response())
}
