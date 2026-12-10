//! The tray (Windows) or menu-bar (macOS) icon and its list of open
//! incidents, with native menus (`tray-icon`/`muda`). Picking an incident
//! opens its sheet: Acknowledge, Resolve, Open in browser.

use crate::fmt;
use lockdown_protocol::{AgentIncident, IncidentStatus};

/// What a menu item does; its id is this, written as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCmd {
    Sheet(i64),
    HubPage,
    Settings,
    Quit,
}

impl MenuCmd {
    pub fn id(self) -> String {
        match self {
            MenuCmd::Sheet(id) => format!("sheet:{id}"),
            MenuCmd::HubPage => "hub".into(),
            MenuCmd::Settings => "settings".into(),
            MenuCmd::Quit => "quit".into(),
        }
    }

    pub fn parse(s: &str) -> Option<MenuCmd> {
        Some(match s {
            "hub" => MenuCmd::HubPage,
            "settings" => MenuCmd::Settings,
            "quit" => MenuCmd::Quit,
            _ => MenuCmd::Sheet(s.strip_prefix("sheet:")?.parse().ok()?),
        })
    }
}

/// "P1 Smoke in the kitchen · #1041 · 5:31 PM · acknowledged by you".
pub fn incident_label(i: &AgentIncident) -> String {
    let first = match i.priority {
        Some(p) => p.to_string(),
        None => i.urgency.as_str().to_string(),
    };
    let mut t = format!(
        "{first} {} · #{} · {}",
        i.title,
        i.number,
        fmt::clock(i.created_at)
    );
    if i.drill {
        t = format!("DRILL · {t}");
    }
    if i.acked_by_me {
        t.push_str(" · acknowledged by you");
    } else if i.status == IncidentStatus::Acknowledged {
        t.push_str(" · acknowledged");
    }
    t
}

/// Menu text: `&` would underline the next letter (Windows) or vanish
/// (macOS), so it's doubled.
pub fn menu_text(s: &str) -> String {
    s.replace('&', "&&")
}

/// The tooltip: Windows keeps at most 127 characters.
pub fn tooltip(status: &str) -> String {
    let t = format!("Lockdown · {status}");
    match t.char_indices().nth(120) {
        Some((i, _)) => format!("{}…", &t[..i]),
        None => t,
    }
}

pub struct Model<'a> {
    pub status: String,
    pub online: bool,
    pub incidents: &'a [AgentIncident],
}

#[cfg(any(windows, target_os = "macos"))]
pub use native::Tray;

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use super::*;
    use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
    use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

    pub struct Tray {
        icon: TrayIcon,
        last: Option<(bool, Option<lockdown_protocol::Colour>, usize)>,
        /// The status line and incident labels last put in the menu.
        items: Option<(String, Vec<(i64, String)>)>,
    }

    impl Tray {
        pub fn new(on_menu: impl Fn(MenuCmd) + Send + Sync + 'static) -> anyhow::Result<Tray> {
            MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
                if let Some(c) = MenuCmd::parse(&e.id.0) {
                    on_menu(c);
                }
            }));
            let icon = TrayIconBuilder::new()
                .with_tooltip("Lockdown")
                .with_icon(icon(false, None, 0)?)
                .build()?;
            Ok(Tray {
                icon,
                last: None,
                items: None,
            })
        }

        /// Updates the icon if its color or count changed, and rebuilds the
        /// menu only if its text did: replacing the menu closes it if it's
        /// open, and this runs on every change and once a minute.
        pub fn update(&mut self, m: &Model) {
            let worst = crate::app::view::worst(m.incidents);
            let key = (m.online, worst, m.incidents.len());
            if self.last != Some(key) {
                if let Ok(i) = icon(m.online, worst, m.incidents.len()) {
                    let _ = self.icon.set_icon(Some(i));
                }
                self.last = Some(key);
            }
            let items = (
                m.status.clone(),
                m.incidents
                    .iter()
                    .map(|i| (i.number, incident_label(i)))
                    .collect(),
            );
            if self.items.as_ref() == Some(&items) {
                return;
            }
            let _ = self.icon.set_tooltip(Some(tooltip(&m.status)));
            let menu = Menu::new();
            let item = |text: &str, cmd: Option<MenuCmd>| {
                let id = cmd.map(MenuCmd::id).unwrap_or_default();
                MenuItem::with_id(id, menu_text(text), cmd.is_some(), None)
            };
            let _ = menu.append(&item(&m.status, None));
            let _ = menu.append(&PredefinedMenuItem::separator());
            if m.incidents.is_empty() {
                let _ = menu.append(&item("No open incidents", None));
            }
            for (id, label) in &items.1 {
                let _ = menu.append(&item(label, Some(MenuCmd::Sheet(*id))));
            }
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&item("Open incidents in browser", Some(MenuCmd::HubPage)));
            let _ = menu.append(&item("Settings…", Some(MenuCmd::Settings)));
            let _ = menu.append(&item("Quit Lockdown", Some(MenuCmd::Quit)));
            self.icon.set_menu(Some(Box::new(menu)));
            self.items = Some(items);
        }
    }

    fn icon(
        online: bool,
        highest: Option<lockdown_protocol::Colour>,
        count: usize,
    ) -> anyhow::Result<Icon> {
        let px = crate::icon::draw(online, highest, count);
        Ok(Icon::from_rgba(px, crate::icon::SIZE, crate::icon::SIZE)?)
    }
}

/// Development builds elsewhere have no tray.
#[cfg(not(any(windows, target_os = "macos")))]
pub struct Tray;

#[cfg(not(any(windows, target_os = "macos")))]
impl Tray {
    pub fn new(_on_menu: impl Fn(MenuCmd) + Send + Sync + 'static) -> anyhow::Result<Tray> {
        Ok(Tray)
    }

    pub fn update(&mut self, _m: &Model) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_ids_round_trip() {
        for c in [
            MenuCmd::Sheet(42),
            MenuCmd::HubPage,
            MenuCmd::Settings,
            MenuCmd::Quit,
        ] {
            assert_eq!(MenuCmd::parse(&c.id()), Some(c));
        }
        assert_eq!(MenuCmd::parse(""), None);
    }

    #[test]
    fn incidents_are_labelled_with_priority_and_who_acked() {
        let mut i = AgentIncident {
            number: 1041,
            title: "Smoke & heat".into(),
            service: "Home".into(),
            status: IncidentStatus::Acknowledged,
            urgency: lockdown_protocol::Urgency::Low,
            priority: None,
            drill: true,
            acked_by_me: false,
            created_at: 0,
        };
        let t = incident_label(&i);
        assert!(t.starts_with("DRILL · low Smoke & heat · #1041 · "), "{t}");
        assert!(t.ends_with(" · acknowledged"), "{t}");
        i.acked_by_me = true;
        i.priority = lockdown_protocol::Priority::new(2);
        assert!(incident_label(&i).contains("P2 Smoke & heat"));
        assert!(incident_label(&i).ends_with("acknowledged by you"));
    }

    #[test]
    fn menu_text_keeps_ampersands() {
        assert_eq!(menu_text("Smoke & heat"), "Smoke && heat");
    }

    #[test]
    fn tooltips_fit_windows() {
        let long = "x".repeat(300);
        assert!(tooltip(&long).encode_utf16().count() < 128);
        assert_eq!(tooltip("Online"), "Lockdown · Online");
    }
}
