//! The UI's pages (ui.md), one route each.

use super::*;
use axum::routing::{get, post};
use axum::Router;
use std::sync::Arc;

pub fn pages() -> Router<Arc<AppState>> {
    Router::new()
        .route("/", get(|| async { Redirect::to("/incidents") }))
        .route("/incidents", get(incidents::list))
        .route("/incidents/bulk", post(incidents::bulk))
        .route(
            "/incidents/act/{action}",
            get(sheet::show_many).post(sheet::act_many),
        )
        .route("/incidents/new", get(trigger::form).post(trigger::send))
        .route("/incidents/new/preview", post(trigger::preview))
        .route("/incidents/notes/{id}", post(incident::edit_note))
        .route("/incidents/notes/{id}/delete", post(delete::note))
        .route("/incidents/{n}", get(incident::page))
        .route("/incidents/{n}/note", post(incident::add_note))
        .route("/incidents/{n}/urgency", post(incident::urgency))
        .route("/incidents/{n}/{action}", get(sheet::show).post(sheet::act))
        .route("/services", get(services::list))
        .route(
            "/services/new",
            get(service_settings::new_form).post(service_settings::create),
        )
        .route("/services/{id}", get(services::activity))
        .route("/services/{id}/incidents", get(services::incidents))
        .route(
            "/services/{id}/delete",
            get(delete::service_form).post(delete::service),
        )
        .route(
            "/services/{id}/integrations",
            get(services::integrations).post(integrations::create),
        )
        .route(
            "/services/{id}/settings",
            get(services::settings).post(service_settings::save),
        )
        .route(
            "/services/{id}/integrations/new",
            get(integrations::new_form),
        )
        .route("/escalation-policies", get(policies::list))
        .route(
            "/escalation-policies/new",
            get(policies::new_form).post(policies::create),
        )
        .route("/escalation-policies/{id}", get(policies::view))
        .route(
            "/escalation-policies/{id}/edit",
            get(policies::edit_form).post(policies::update),
        )
        .route("/escalation-policies/{id}/delete", post(policies::delete))
        .route("/people", get(people::list))
        .route("/people/{id}", get(people::page))
        .route(
            "/people/{id}/delete",
            get(delete::person_form).post(delete::person),
        )
        .route("/people/{id}/presence", post(presence::save))
        .route("/people/{id}/policies", post(memberships::add))
        .route(
            "/people/{id}/policies/{pid}/remove",
            post(memberships::remove),
        )
        .route(
            "/people/{id}/methods/new",
            get(methods::method_form).post(methods::method_create),
        )
        .route(
            "/people/{id}/methods/{mid}/delete",
            post(methods::method_delete),
        )
        .route(
            "/people/{id}/rules/new",
            get(people_edit::rule_new).post(people_edit::rule_create),
        )
        .route(
            "/people/{id}/rules/{rid}",
            get(people_edit::rule_edit).post(people_edit::rule_save),
        )
        .route(
            "/people/{id}/rules/{rid}/delete",
            post(people_edit::rule_delete),
        )
        .route("/services/{id}/trigger", get(trigger::old))
        .route("/maintenance", get(maintenance::list))
        .route(
            "/maintenance/new",
            get(maintenance::new_form).post(maintenance::create),
        )
        .route(
            "/maintenance/{id}",
            get(maintenance::show).post(maintenance::update),
        )
        .route("/maintenance/{id}/end", post(maintenance::end))
        .route("/maintenance/{id}/delete", post(delete::window))
        .route("/services/{id}/maintenance", post(maintenance::start_now))
        .route("/integrations", get(integrations::list))
        .route("/integrations/home-assistant/connect", post(ha::connect))
        .route(
            "/integrations/home-assistant/disconnect",
            post(ha::disconnect),
        )
        .route("/integrations/{id}", get(integrations::guide))
        .route("/integrations/{id}/rotate", post(integrations::rotate))
        .route("/integrations/{id}/watch", post(integrations::watch))
        .route("/integrations/{id}/delete", post(integrations::delete))
        .route("/events", get(events))
        .route("/sign-in", get(auth::sign_in))
        .route("/auth/callback", get(auth::callback))
        .route("/sign-out", post(auth::sign_out))
}
