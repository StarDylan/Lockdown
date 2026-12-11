//! Putting a person on an escalation policy, or taking them off, from their
//! profile (V51). Policies are setup, so only admins can.

use super::{bad_request, form_values, St, User, WebResult};
use crate::db;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::response::{IntoResponse, Redirect, Response};
use serde_json::json;

pub async fn add(State(s): St, u: User, Path(id): Path<i64>, body: Bytes) -> WebResult<Response> {
    u.require_admin()?;
    let one = |k: &str| form_values(&body, k).pop().unwrap_or_default();
    let policy: i64 = one("policy")
        .parse()
        .map_err(|_| bad_request("Pick a policy."))?;
    let layer: i64 = one("layer").parse().unwrap_or(1).max(1);
    let db = &s.engine.db;
    if !db::add_to_layer(db, policy, layer, id).await? {
        return Err(bad_request(format!("That policy has no layer {layer}.")));
    }
    let change = json!({ "added": id, "layer": layer });
    db::audit(
        db,
        s.engine.now(),
        Some(u.person.id),
        "policy",
        &policy.to_string(),
        &change,
    )
    .await?;
    Ok(Redirect::to(&format!("/people/{id}#policies")).into_response())
}

pub async fn remove(
    State(s): St,
    u: User,
    Path((id, policy)): Path<(i64, i64)>,
) -> WebResult<Response> {
    u.require_admin()?;
    let db = &s.engine.db;
    db::remove_from_policy(db, policy, id).await?;
    let change = json!({ "removed": id });
    db::audit(
        db,
        s.engine.now(),
        Some(u.person.id),
        "policy",
        &policy.to_string(),
        &change,
    )
    .await?;
    Ok(Redirect::to(&format!("/people/{id}#policies")).into_response())
}
