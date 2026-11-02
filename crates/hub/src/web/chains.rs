//! Chains (D33, P5): the chain builder, with a live preview of who a chain
//! would reach right now. Saving syncs the chain's Grafana contact point.

use super::chain_form::{parse, summary, ChainForm, Opts};
use super::{not_found, render, Layout, St, User, WebResult};
use crate::db;
use crate::engine::Actor;
use crate::routing::{AlarmCtx, Chain, Endpoint, IfNobody, Outcome};
use askama::Template;
use axum::extract::{Form, Path, State};
use axum::response::{Html, IntoResponse, Redirect, Response};
use lockdown_protocol::Level;
use serde_json::json;

pub struct ListRow {
    pub slug: String,
    pub name: String,
    pub summary: String,
    pub if_nobody: &'static str,
    pub builtin: bool,
    pub synced: String,
    pub used_by: Vec<String>,
}

#[derive(Template)]
#[template(path = "chains.html")]
struct ListPage {
    l: Layout,
    rows: Vec<ListRow>,
}

fn used_by(s: &super::AppState, slug: &str) -> Vec<String> {
    s.engine
        .routes_list()
        .into_iter()
        .filter(|r| r.def.steps.iter().any(|st| st.chain_slug == slug))
        .map(|r| r.def.name)
        .collect()
}

pub async fn list(State(s): St, u: User) -> WebResult<Html<String>> {
    let names = super::alarms::names(&s.engine).await?;
    let mut rows = vec![];
    for r in db::chain_rows(&s.engine.db).await? {
        let c = r.chain()?;
        rows.push(ListRow {
            summary: summary(&c, &names),
            if_nobody: match c.if_nobody {
                IfNobody::Wait => "wait",
                IfNobody::Skip => "skip",
                IfNobody::Everyone => "everyone's phones",
            },
            synced: r
                .synced_at
                .map(|t| format!("synced {}", crate::time::date_time(t)))
                .unwrap_or_else(|| "not synced yet".into()),
            used_by: used_by(&s, &c.slug),
            builtin: r.builtin,
            slug: c.slug,
            name: c.name,
        });
    }
    Ok(render(&ListPage {
        l: u.page("chains", "Chains"),
        rows,
    }))
}

#[derive(Template)]
#[template(path = "chain.html")]
struct EditPage {
    l: Layout,
    f: ChainForm,
    o: Opts,
    is_new: bool,
    builtin: bool,
    used_by: Vec<String>,
    preview: Vec<String>,
    outcome: String,
    message: Option<String>,
}

fn describe(e: &Endpoint, names: &std::collections::HashMap<String, String>) -> String {
    let name = names
        .get(e.person())
        .cloned()
        .unwrap_or_else(|| e.person().to_string());
    match e {
        Endpoint::Phone { .. } => format!("{name}'s phone"),
        Endpoint::Desktop { device, .. } => format!("{name}'s computer ({device})"),
    }
}

async fn page(
    s: &super::AppState,
    u: &User,
    f: ChainForm,
    is_new: bool,
    message: Option<String>,
) -> WebResult<Html<String>> {
    let o = Opts::load(&s.engine).await?;
    let chain = f.chain();
    let level: Level = f.preview_level.parse().unwrap_or(Level::Warning);
    let r = s
        .engine
        .preview(
            &chain,
            &AlarmCtx {
                level,
                person: Some(f.preview_person.clone()).filter(|p| !p.is_empty()),
                backup: Some(f.preview_backup.clone()).filter(|p| !p.is_empty()),
            },
        )
        .await?;
    let names = super::alarms::names(&s.engine).await?;
    let outcome = match &r.outcome {
        Outcome::Target { index } => format!("Target {} matches.", index + 1),
        Outcome::IfNobodyEveryone => "Nobody matches, so everyone's phones get it.".into(),
        Outcome::Waiting => "Nobody matches: the alarm waits until someone does.".into(),
        Outcome::Skipped => "Nobody matches: this step is skipped.".into(),
        Outcome::EmergencyEveryone => "Level 5 always reaches everyone on every device.".into(),
        Outcome::CriticalNeverWaits => {
            "Nobody matches, and Level 4+ never waits: everyone's phones get it.".into()
        }
    };
    let builtin = db::chain_rows(&s.engine.db)
        .await?
        .iter()
        .any(|r| r.slug == f.slug && r.builtin);
    Ok(render(&EditPage {
        l: u.page(
            "chains",
            if is_new {
                "New chain".to_string()
            } else {
                f.name.clone()
            },
        ),
        used_by: used_by(s, &f.slug),
        preview: r.endpoints.iter().map(|e| describe(e, &names)).collect(),
        outcome,
        builtin,
        is_new,
        o,
        f,
        message,
    }))
}

pub async fn edit(State(s): St, u: User, Path(slug): Path<String>) -> WebResult<Html<String>> {
    let c = db::chains(&s.engine.db)
        .await?
        .into_iter()
        .find(|c| c.slug == slug)
        .ok_or_else(|| not_found("That chain"))?;
    page(&s, &u, ChainForm::from_chain(&c), false, None).await
}

pub async fn new_form(State(s): St, u: User) -> WebResult<Html<String>> {
    u.require_admin()?;
    let c = Chain {
        slug: "new".into(),
        name: String::new(),
        targets: crate::defaults::builtin_chains()[0].targets.clone(),
        if_nobody: IfNobody::Skip,
    };
    page(&s, &u, ChainForm::from_chain(&c), true, None).await
}

pub async fn submit_new(st: St, u: User, form: Form<Vec<(String, String)>>) -> WebResult<Response> {
    submit(st, u, Path("new".into()), form).await
}

/// Every button on the builder posts here; `op` says which.
pub async fn submit(
    State(s): St,
    u: User,
    Path(slug): Path<String>,
    Form(raw): Form<Vec<(String, String)>>,
) -> WebResult<Response> {
    u.require_admin()?;
    let (mut f, op) = parse(&slug, &raw);
    let is_new = slug == "new";
    match op.as_str() {
        "save" => {
            if f.name.trim().is_empty() {
                return Ok(
                    page(&s, &u, f, is_new, Some("Give the chain a name.".into()))
                        .await?
                        .into_response(),
                );
            }
            if is_new {
                f.slug = super::welcome::slugify(&f.name);
                if f.slug.is_empty()
                    || f.slug == "new"
                    || db::chains(&s.engine.db)
                        .await?
                        .iter()
                        .any(|c| c.slug == f.slug)
                {
                    return Ok(page(
                        &s,
                        &u,
                        f,
                        is_new,
                        Some("That name is taken; choose another.".into()),
                    )
                    .await?
                    .into_response());
                }
            }
            let c = f.chain();
            db::save_chain(&s.engine.db, &c, false).await?;
            db::audit(
                &s.engine.db,
                s.engine.clock.now(),
                Some(&u.person.id),
                "chain",
                &c.slug,
                &json!(c),
            )
            .await?;
            let msg = match s.sync.sync_chain(&c).await {
                Ok(()) => "Saved, and synced to Grafana as a contact point.".to_string(),
                Err(e) => format!("Saved, but syncing to Grafana failed: {e:#}. It will retry."),
            };
            Ok(page(&s, &u, f, false, Some(msg)).await?.into_response())
        }
        "duplicate" => {
            f.name = format!("Copy of {}", f.name);
            f.slug = "new".into();
            Ok(page(&s, &u, f, true, None).await?.into_response())
        }
        // add, remove-N, up-N, preview: just re-render with the change.
        _ => Ok(page(&s, &u, f, is_new, None).await?.into_response()),
    }
}

#[derive(serde::Deserialize)]
pub struct TestForm {
    level: String,
}

pub async fn test(
    State(s): St,
    u: User,
    Path(slug): Path<String>,
    Form(f): Form<TestForm>,
) -> WebResult<Response> {
    let level: Level = f.level.parse().unwrap_or(Level::Notice);
    let id = s
        .engine
        .drill(
            level,
            Some(&format!("chain:{slug}")),
            &Actor::person(&u.person.id, "hub page"),
        )
        .await?;
    Ok(Redirect::to(&format!("/alarms/{id}")).into_response())
}

pub async fn delete(State(s): St, u: User, Path(slug): Path<String>) -> WebResult<Response> {
    u.require_admin()?;
    let used = used_by(&s, &slug);
    if !used.is_empty() {
        return Err(anyhow::anyhow!(
            "Routes {} still use this chain; change them in Grafana first.",
            used.join(", ")
        )
        .into());
    }
    db::delete_chain(&s.engine.db, &slug).await?;
    if let Err(e) = s.sync.delete_chain(&slug).await {
        tracing::warn!("removing contact point for {slug}: {e:#}");
    }
    db::audit(
        &s.engine.db,
        s.engine.clock.now(),
        Some(&u.person.id),
        "chain",
        &slug,
        &json!({ "deleted": true }),
    )
    .await?;
    Ok(Redirect::to("/chains").into_response())
}
