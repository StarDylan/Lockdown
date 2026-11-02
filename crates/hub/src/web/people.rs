//! People (D45): who's in the household, their phone, and which Home
//! Assistant entities say whether they're home, awake or in a meeting.
//! Any entity works; the page shows what each one says right now.

use super::presence::{sources, Source};
use super::{not_found, render, Layout, St, User, WebResult};
use crate::db::{self, PersonRow};
use crate::ha::{refresh_person, EntityState};
use askama::Template;
use axum::extract::{Form, Path, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::json;

pub struct Row {
    pub p: PersonRow,
    pub linked: bool,
    pub sources: Vec<Source>,
}

#[derive(Template)]
#[template(path = "people.html")]
struct ListPage {
    l: Layout,
    rows: Vec<Row>,
    ha_connected: bool,
}

pub async fn list(State(s): St, u: User) -> WebResult<Html<String>> {
    let mut rows = vec![];
    for p in db::people(&s.engine.db).await? {
        rows.push(Row {
            linked: db::is_linked(&s.engine.db, &p.id).await?,
            sources: sources(&s, &p),
            p,
        });
    }
    Ok(render(&ListPage {
        l: u.page("people", "People"),
        rows,
        ha_connected: s.ha.connected.load(std::sync::atomic::Ordering::SeqCst),
    }))
}

#[derive(Template)]
#[template(path = "person.html")]
struct EditPage {
    l: Layout,
    p: PersonRow,
    is_new: bool,
    linked: bool,
    can_edit: bool,
    sources: Vec<Source>,
    entities: Vec<EntityState>,
    notify: Vec<String>,
    message: Option<String>,
}

async fn edit_page(
    s: &super::AppState,
    u: &User,
    p: PersonRow,
    is_new: bool,
    message: Option<String>,
) -> WebResult<Html<String>> {
    let can_edit = u.is_admin() || u.person.id == p.id;
    Ok(render(&EditPage {
        l: u.page(
            "people",
            if is_new {
                "Add person".to_string()
            } else {
                p.name.clone()
            },
        ),
        linked: !is_new && db::is_linked(&s.engine.db, &p.id).await?,
        sources: sources(s, &p),
        entities: s.ha.entities(),
        notify: s.ha.notify_services(),
        can_edit,
        is_new,
        p,
        message,
    }))
}

pub async fn edit(State(s): St, u: User, Path(id): Path<String>) -> WebResult<Html<String>> {
    let p = db::person(&s.engine.db, &id)
        .await?
        .ok_or_else(|| not_found("That person"))?;
    edit_page(&s, &u, p, false, None).await
}

pub async fn new_form(State(s): St, u: User) -> WebResult<Html<String>> {
    u.require_admin()?;
    let p = PersonRow {
        home_states: "home".into(),
        awake_states: "on".into(),
        meeting_states: "on".into(),
        roles: "member".into(),
        ..PersonRow::default()
    };
    edit_page(&s, &u, p, true, None).await
}

#[derive(Deserialize)]
pub struct PersonForm {
    #[serde(default)]
    id: String,
    name: String,
    #[serde(default)]
    notify: String,
    #[serde(default)]
    home_entity: String,
    #[serde(default)]
    home_states: String,
    #[serde(default)]
    awake_entity: String,
    #[serde(default)]
    awake_states: String,
    #[serde(default)]
    meeting_entity: String,
    #[serde(default)]
    meeting_states: String,
}

fn opt(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.strip_prefix("notify.").unwrap_or(t).to_string())
}

fn or_default(s: &str, d: &str) -> String {
    let t = s.trim();
    if t.is_empty() {
        d.into()
    } else {
        t.into()
    }
}

async fn store(
    s: &super::AppState,
    u: &User,
    mut p: PersonRow,
    f: PersonForm,
) -> WebResult<Response> {
    p.name = f.name.trim().to_string();
    if p.name.is_empty() {
        return Err(anyhow::anyhow!("A person needs a name.").into());
    }
    p.ha_notify_service = opt(&f.notify);
    p.ha_home_entity = opt(&f.home_entity);
    p.home_states = or_default(&f.home_states, "home");
    p.ha_awake_entity = opt(&f.awake_entity);
    p.awake_states = or_default(&f.awake_states, "on");
    p.ha_calendar_entity = opt(&f.meeting_entity);
    p.meeting_states = or_default(&f.meeting_states, "on");
    let now = s.engine.clock.now();
    db::upsert_person(&s.engine.db, &p, now).await?;
    db::audit(
        &s.engine.db,
        now,
        Some(&u.person.id),
        "person",
        &p.id,
        &json!(p),
    )
    .await?;
    refresh_person(&s.engine, &s.ha, &p).await?;
    Ok(Redirect::to(&format!("/people/{}?saved=1", p.id)).into_response())
}

pub async fn create(State(s): St, u: User, Form(f): Form<PersonForm>) -> WebResult<Response> {
    u.require_admin()?;
    let id = super::welcome::slugify(if f.id.trim().is_empty() {
        &f.name
    } else {
        &f.id
    });
    if id.is_empty() || db::person(&s.engine.db, &id).await?.is_some() {
        return Err(anyhow::anyhow!("Choose an ID that isn't taken (a-z, 0-9 and -).").into());
    }
    let p = PersonRow {
        id,
        roles: "member".into(),
        ..PersonRow::default()
    };
    store(&s, &u, p, f).await
}

pub async fn save(
    State(s): St,
    u: User,
    Path(id): Path<String>,
    Form(f): Form<PersonForm>,
) -> WebResult<Response> {
    if !(u.is_admin() || u.person.id == id) {
        return Err(super::forbidden());
    }
    let p = db::person(&s.engine.db, &id)
        .await?
        .ok_or_else(|| not_found("That person"))?;
    store(&s, &u, p, f).await
}

pub async fn test_push(State(s): St, u: User, Path(id): Path<String>) -> WebResult<Html<String>> {
    let p = db::person(&s.engine.db, &id)
        .await?
        .ok_or_else(|| not_found("That person"))?;
    let msg = match s.engine.test_push(&p).await {
        Ok(()) => format!(
            "Test push sent to {}. Check the phone.",
            p.ha_notify_service.clone().unwrap_or_default()
        ),
        Err(e) => format!("The test push failed: {e:#}"),
    };
    edit_page(&s, &u, p, false, Some(msg)).await
}

pub async fn unlink(State(s): St, u: User, Path(id): Path<String>) -> WebResult<Response> {
    u.require_admin()?;
    db::link_subject(&s.engine.db, &id, None).await?;
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        Some(&u.person.id),
        "person",
        &id,
        &json!({ "unlinked_sign_in": true }),
    )
    .await?;
    Ok(Redirect::to(&format!("/people/{id}")).into_response())
}

pub async fn delete(State(s): St, u: User, Path(id): Path<String>) -> WebResult<Response> {
    u.require_admin()?;
    if id == u.person.id {
        return Err(anyhow::anyhow!("You can't remove yourself.").into());
    }
    db::delete_person(&s.engine.db, &id).await?;
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        Some(&u.person.id),
        "person",
        &id,
        &json!({ "deleted": true }),
    )
    .await?;
    Ok(Redirect::to("/people").into_response())
}
