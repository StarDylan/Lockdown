//! Adding and deleting contact methods (notifications.md). Phones, notify
//! services and scripts are picked from what Home Assistant reported, or
//! typed in. Desktops come from pairing a computer (`computers.rs`), and
//! deleting one unpairs it.

use super::auth::Layout;
use super::people::load;
use super::{form_values, not_found, render, St, User, WebResult};
use crate::db::{self, Catalog, Person};
use crate::model::MethodKind;
use askama::Template;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};

#[derive(Template)]
#[template(path = "method_new.html")]
struct MethodPage {
    l: Layout,
    p: Person,
    kinds: Vec<MethodKind>,
    catalog: Catalog,
    error: Option<String>,
}

/// What can be typed in: everything but desktops, which are paired.
fn typed_kinds() -> Vec<MethodKind> {
    MethodKind::ALL
        .into_iter()
        .filter(|k| *k != MethodKind::Desktop)
        .collect()
}

pub async fn method_form(State(s): St, u: User, Path(id): Path<i64>) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    Ok(render(&MethodPage {
        l: u.layout("people", format!("Add a contact method for {}", p.name)),
        p,
        kinds: typed_kinds(),
        catalog: db::ha_link(&s.engine.db).await?.catalog,
        error: None,
    }))
}

pub async fn method_create(
    State(s): St,
    u: User,
    Path(id): Path<i64>,
    body: Bytes,
) -> WebResult<Response> {
    let p = load(&s, &u, id, true).await?;
    let one = |k: &str| form_values(&body, k).pop().unwrap_or_default();
    let catalog = db::ha_link(&s.engine.db).await?.catalog;
    // Picked from Home Assistant's list ("push|notify.mobile_app_x"), or typed.
    let pick = one("pick");
    let (kind, mut name, address) = match pick.split_once('|') {
        Some((k, a)) => (MethodKind::parse(k), one("pick_name"), a.to_string()),
        None => (MethodKind::parse(&one("kind")), one("name"), one("address")),
    };
    if name.trim().is_empty() && !pick.is_empty() {
        name = catalog.name_of(&address).unwrap_or(&address).to_string();
    }
    let name = name.trim().chars().take(80).collect::<String>();
    let address = address.trim().chars().take(200).collect::<String>();
    let error = match kind {
        None => Some("Pick a kind."),
        Some(_) if name.is_empty() => Some("Give it a name, like iPhone or Mac."),
        Some(MethodKind::Desktop) => {
            Some("Desktops are added by pairing the computer's Lockdown agent.")
        }
        Some(_) if address.is_empty() => {
            Some("Give the Home Assistant service or script, like notify.mobile_app_dylans_iphone.")
        }
        _ => None,
    };
    let (Some(kind), None) = (kind, error) else {
        return Ok(render(&MethodPage {
            l: u.layout("people", format!("Add a contact method for {}", p.name)),
            p,
            kinds: typed_kinds(),
            catalog,
            error: error.map(String::from),
        }));
    };
    db::create_contact_method(&s.engine.db, id, kind, &name, &address, s.engine.now()).await?;
    Ok(Redirect::to(&format!("/people/{id}")).into_response())
}

pub async fn method_delete(
    State(s): St,
    u: User,
    Path((id, mid)): Path<(i64, i64)>,
) -> WebResult<Response> {
    load(&s, &u, id, true).await?;
    let m = db::contact_method(&s.engine.db, mid).await?;
    let Some(m) = m.filter(|m| m.person_id == id) else {
        return Err(not_found("such contact method"));
    };
    if m.kind() == MethodKind::Desktop {
        super::computers::unpair(&s, &u, &m.address).await?;
    }
    db::delete_contact_method(&s.engine.db, mid).await?;
    Ok(Redirect::to(&format!("/people/{id}")).into_response())
}
