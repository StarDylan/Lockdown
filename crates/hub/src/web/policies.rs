//! Escalation policies (notifications.md): everyone can see them; admins
//! add, edit and delete them.

use super::auth::Layout;
use super::rule_parse::conditions;
use super::{bad_request, form_values, not_found, render, St, User, WebResult};
use crate::db::{self, Layer, LayerFields, Person, Policy, PolicyFields};
use crate::model::{Condition, IfUnknown, Urgency};
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};

struct Row {
    p: Policy,
    layers: Vec<Layer>,
    services: Vec<(i64, String)>,
}

#[derive(Template)]
#[template(path = "policies.html")]
struct ListPage {
    l: Layout,
    rows: Vec<Row>,
}

pub async fn list(State(s): St, u: User) -> WebResult<Response> {
    let db = &s.engine.db;
    let mut rows = vec![];
    for p in db::policies(db).await? {
        rows.push(Row {
            layers: db::layers(db, p.id).await?,
            services: db::policy_services(db, p.id).await?,
            p,
        });
    }
    Ok(render(&ListPage {
        l: u.layout("policies", "Escalation Policies"),
        rows,
    }))
}

#[derive(Template)]
#[template(path = "policy.html")]
struct ViewPage {
    l: Layout,
    r: Row,
    warnings: Vec<String>,
}

pub async fn view(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let db = &s.engine.db;
    let p = db::policy(db, id)
        .await?
        .ok_or_else(|| not_found("such escalation policy"))?;
    let r = Row {
        layers: db::layers(db, id).await?,
        services: db::policy_services(db, id).await?,
        p,
    };
    let warnings = warnings(&s, &r.layers).await?;
    Ok(render(&ViewPage {
        l: u.layout("policies", r.p.name.clone()),
        r,
        warnings,
    }))
}

/// Setups that would leave a high-urgency incident reaching nobody.
async fn warnings(s: &super::AppState, layers: &[Layer]) -> anyhow::Result<Vec<String>> {
    let db = &s.engine.db;
    let mut out = vec![];
    if layers.is_empty() {
        out.push("This policy has no layers, so it assigns nobody.".into());
    }
    let everyone = db::people(db).await?;
    let mut seen = vec![];
    for (i, l) in layers.iter().enumerate() {
        if !l.everyone && l.people.is_empty() {
            out.push(format!("Layer {} has nobody in it.", i + 1));
        }
        for p in everyone.iter().filter(|p| l.has(p.id)) {
            if !seen.contains(&p.id) && !db::reaches(db, p.id, Urgency::Emergency).await? {
                out.push(format!(
                    "{} has no emergency rule that reaches a contact method, so an emergency won't reach them.",
                    p.name
                ));
            }
            seen.push(p.id);
        }
    }
    Ok(out)
}

#[derive(Template)]
#[template(path = "policy_form.html")]
struct FormPage {
    l: Layout,
    id: Option<i64>,
    f: PolicyFields,
    people: Vec<Person>,
    error: Option<String>,
}

pub async fn new_form(State(s): St, u: User) -> WebResult<Response> {
    u.require_admin()?;
    let f = PolicyFields {
        layers: vec![LayerFields {
            delay_min: 10,
            everyone: false,
            people: vec![u.person.id],
            conditions: vec![],
            if_unknown: IfUnknown::Notify,
        }],
        ..PolicyFields::default()
    };
    form_page(&s, u, None, f, None).await
}

pub async fn edit_form(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    let p = db::policy(db, id)
        .await?
        .ok_or_else(|| not_found("such escalation policy"))?;
    let layers = db::layers(db, id).await?;
    let f = PolicyFields {
        name: p.name,
        description: p.description,
        repeat_count: p.repeat_count,
        layers: layers
            .into_iter()
            .map(|l| LayerFields {
                delay_min: l.delay_min,
                everyone: l.everyone,
                people: l.people.into_iter().map(|(id, _)| id).collect(),
                conditions: l.conditions,
                if_unknown: l.if_unknown,
            })
            .collect(),
    };
    form_page(&s, u, Some(id), f, None).await
}

async fn form_page(
    s: &super::AppState,
    u: User,
    id: Option<i64>,
    f: PolicyFields,
    error: Option<String>,
) -> WebResult<Response> {
    let title = if id.is_some() {
        format!("Edit {}", f.name)
    } else {
        "New escalation policy".into()
    };
    Ok(render(&FormPage {
        l: u.layout("policies", title),
        id,
        f,
        people: db::people(&s.engine.db).await?,
        error,
    }))
}

/// Reads the form. `op` is `save`, `add` (a layer) or `remove-N`.
fn parse(body: &[u8]) -> (PolicyFields, String) {
    let one = |k: &str| form_values(body, k).pop().unwrap_or_default();
    let count: usize = one("layers").parse().unwrap_or(1).min(20);
    let mut layers: Vec<LayerFields> = (0..count)
        .map(|i| {
            let (conditions, if_unknown) = conditions(body, &format!("_{i}"));
            LayerFields {
                delay_min: one(&format!("delay_{i}")).trim().parse().unwrap_or(10),
                everyone: !one(&format!("everyone_{i}")).is_empty(),
                people: form_values(body, &format!("people_{i}"))
                    .iter()
                    .filter_map(|p| p.parse().ok())
                    .collect(),
                conditions,
                if_unknown,
            }
        })
        .collect();
    let op = one("op");
    if op == "add" {
        layers.push(LayerFields {
            delay_min: 10,
            everyone: false,
            people: vec![],
            conditions: vec![],
            if_unknown: IfUnknown::Notify,
        });
    } else if let Some(i) = op
        .strip_prefix("remove-")
        .and_then(|i| i.parse::<usize>().ok())
    {
        if i < layers.len() {
            layers.remove(i);
        }
    }
    let f = PolicyFields {
        name: one("name").trim().to_string(),
        description: one("description").trim().chars().take(500).collect(),
        repeat_count: one("repeat_count").trim().parse().unwrap_or(0),
        layers,
    };
    (f, op)
}

fn check(f: &PolicyFields) -> Result<(), String> {
    if f.name.is_empty() || f.name.chars().count() > 80 {
        return Err("The name must be 1 to 80 characters.".into());
    }
    if !(0..=9).contains(&f.repeat_count) {
        return Err("Repeat is 0 to 9 times.".into());
    }
    if f.layers.is_empty() {
        return Err("A policy needs at least one layer.".into());
    }
    if f.layers.iter().any(|l| !(1..=1440).contains(&l.delay_min)) {
        return Err("Each layer escalates after 1 to 1440 minutes.".into());
    }
    Ok(())
}

pub async fn create(State(s): St, u: User, body: Bytes) -> WebResult<Response> {
    save(&s, u, None, &body).await
}

pub async fn update(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    body: Bytes,
) -> WebResult<Response> {
    save(&s, u, Some(id), &body).await
}

async fn save(s: &super::AppState, u: User, id: Option<i64>, body: &[u8]) -> WebResult<Response> {
    u.require_admin()?;
    let (f, op) = parse(body);
    if op != "save" {
        return form_page(s, u, id, f, None).await;
    }
    if let Err(e) = check(&f) {
        return form_page(s, u, id, f, Some(e)).await;
    }
    let db = &s.engine.db;
    if let Some(other) = db::policy_by_name(db, &f.name).await? {
        if Some(other.id) != id {
            let e = format!("There's already a policy called {}.", f.name);
            return form_page(s, u, id, f, Some(e)).await;
        }
    }
    let now = s.engine.now();
    let id = match id {
        Some(id) => {
            db::update_policy(db, id, &f).await?;
            id
        }
        None => db::create_policy(db, &f, now).await?,
    };
    let only_if: Vec<String> = f
        .layers
        .iter()
        .map(|l| Condition::format_list(&l.conditions))
        .collect();
    let change = serde_json::json!({
        "name": f.name, "layers": f.layers.len(), "repeat": f.repeat_count, "only_if": only_if,
    });
    db::audit(
        db,
        now,
        Some(u.person.id),
        "policy",
        &id.to_string(),
        &change,
    )
    .await?;
    Ok(Redirect::to(&format!("/escalation-policies/{id}")).into_response())
}

pub async fn delete(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    if db::policy(db, id).await?.is_none() {
        return Err(bad_request("There's no such escalation policy."));
    }
    db::delete_policy(db, id).await?;
    db::forget(db, "policy", &id.to_string()).await?;
    Ok(Redirect::to("/escalation-policies").into_response())
}
