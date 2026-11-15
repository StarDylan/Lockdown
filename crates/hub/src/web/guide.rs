//! Guide: how to make a Grafana alert rule that Lockdown picks up, and
//! how to make an alarm from Home Assistant with a blueprint (D62), step
//! by step, with the escalation policies and people filled in from this hub.

use super::{render, Layout, St, User, WebResult};
use crate::db;
use askama::Template;
use axum::extract::State;
use axum::response::Html;

pub struct GuideRoute {
    /// The `policy` label value.
    pub name: String,
    /// e.g. "right away: Person on the alarm · after 30 min: Their backup".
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

/// Where the blueprints are, for Home Assistant's "Import blueprint".
const BLUEPRINTS: &str =
    "https://github.com/StarDylan/Lockdown/blob/main/homeassistant/blueprints/automation/lockdown";

#[derive(Template)]
#[template(path = "guide_ha.html")]
struct HaGuidePage {
    l: Layout,
    repo: &'static str,
    routes: Vec<GuideRoute>,
    people: Vec<(String, String)>,
}

/// This hub's policies and people, for both guides.
async fn policies_and_people(
    s: &super::AppState,
) -> WebResult<(Vec<GuideRoute>, Vec<(String, String)>)> {
    let people_rows = db::people(&s.engine.db).await?;
    let routes = db::policies(&s.engine.db)
        .await?
        .into_iter()
        .map(|p| GuideRoute {
            steps: super::policies::summary(&p, &people_rows),
            name: p.slug,
        })
        .collect();
    let people = people_rows.into_iter().map(|p| (p.id, p.name)).collect();
    Ok((routes, people))
}

pub async fn guide(State(s): St, u: User) -> WebResult<Html<String>> {
    let (routes, people) = policies_and_people(&s).await?;
    Ok(render(&GuidePage {
        l: u.page("guide", "Guide: a Grafana alert"),
        routes,
        people,
    }))
}

pub async fn home_assistant(State(s): St, u: User) -> WebResult<Html<String>> {
    let (routes, people) = policies_and_people(&s).await?;
    Ok(render(&HaGuidePage {
        l: u.page("guide", "Guide: a Home Assistant alarm"),
        repo: BLUEPRINTS,
        routes,
        people,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_policies_people_and_grafana_templates() {
        let page = GuidePage {
            l: Layout {
                title: "Guide".into(),
                nav: "guide",
                user_name: "Dylan".into(),
                user_id: "dylan".into(),
                is_admin: true,
                live: false,
                code_red: vec![],
                trouble: None,
            },
            routes: vec![GuideRoute {
                name: "with-backup".into(),
                steps: "right away: Person on the alarm · after 30 min: Their backup".into(),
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
