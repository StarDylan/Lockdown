//! Guide: how to make a Grafana alert rule that Lockdown picks up, step
//! by step, with the routes and people filled in from this hub.

use super::{render, Layout, St, User, WebResult};
use crate::db;
use crate::time::format_duration;
use askama::Template;
use axum::extract::State;
use axum::response::Html;
use std::time::Duration;

pub struct GuideRoute {
    pub name: String,
    /// e.g. "right away: Person on the alarm · after 30m: Their backup".
    pub steps: String,
}

#[derive(Template)]
#[template(path = "guide.html")]
struct GuidePage {
    l: Layout,
    routes: Vec<GuideRoute>,
    /// (id, name) of every hub person, for the `person` label.
    people: Vec<(String, String)>,
}

pub async fn guide(State(s): St, u: User) -> WebResult<Html<String>> {
    let mut routes = vec![];
    for r in s.engine.routes_list() {
        let mut steps = vec![];
        for st in &r.def.steps {
            let when = if st.delay == 0 {
                "right away".to_string()
            } else {
                let d = Duration::from_millis(st.delay.max(0) as u64);
                format!("after {}", format_duration(d))
            };
            steps.push(format!(
                "{when}: {}",
                s.engine.chain_name(&st.chain_slug).await
            ));
        }
        routes.push(GuideRoute {
            name: r.def.name,
            steps: steps.join(" · "),
        });
    }
    let people = db::people(&s.engine.db)
        .await?
        .into_iter()
        .map(|p| (p.id, p.name))
        .collect();
    Ok(render(&GuidePage {
        l: u.page("guide", "Guide: a Grafana alert"),
        routes,
        people,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_routes_people_and_grafana_templates() {
        let page = GuidePage {
            l: Layout {
                title: "Guide".into(),
                nav: "guide",
                user_name: "Dylan".into(),
                user_id: "dylan".into(),
                is_admin: true,
                live: false,
                code_red: vec![],
            },
            routes: vec![GuideRoute {
                name: "with-backup".into(),
                steps: "right away: Person on the alarm · after 30m: Their backup".into(),
            }],
            people: vec![
                ("dylan".into(), "Dylan".into()),
                ("sam".into(), "Sam".into()),
            ],
        };
        let html = page.render().unwrap();
        assert!(html.contains("<code>with-backup</code>"));
        assert!(html.contains("<code>sam</code> (Sam)"));
        // Grafana's own template syntax comes through literally.
        assert!(html.contains("{{ humanize $values.B.Value }}"));
        assert!(html.contains(r#"href="/guide" aria-current="page""#));
    }
}
