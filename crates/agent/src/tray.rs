//! The tray (Windows) or menu-bar (macOS) icon and its list of active
//! alarms, with native menus (`tray-icon`/`muda`). Picking an alarm opens
//! its confirmation sheet.

use crate::fmt;
use lockdown_protocol::{AgentAlarm, AlarmState};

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

/// "● L5 Smoke in the kitchen · 5:31 PM · acked by you".
pub fn alarm_label(a: &AgentAlarm) -> String {
    let mut t = format!(
        "L{} {} · {}",
        a.level.number(),
        a.title,
        fmt::clock(a.fired_at)
    );
    if a.is_drill {
        t = format!("DRILL · {t}");
    }
    if a.acked_by_me {
        t.push_str(" · acked by you");
    } else if a.state == AlarmState::Acknowledged {
        t.push_str(" · acked");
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
    pub alarms: &'a [AgentAlarm],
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
        last: Option<(bool, Option<lockdown_protocol::Level>, usize)>,
        /// The status line and alarm labels last put in the menu.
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
            let highest = crate::app::view::highest(m.alarms);
            let key = (m.online, highest, m.alarms.len());
            if self.last != Some(key) {
                if let Ok(i) = icon(m.online, highest, m.alarms.len()) {
                    let _ = self.icon.set_icon(Some(i));
                }
                self.last = Some(key);
            }
            let items = (
                m.status.clone(),
                m.alarms.iter().map(|a| (a.id, alarm_label(a))).collect(),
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
            if m.alarms.is_empty() {
                let _ = menu.append(&item("No active alarms", None));
            }
            for (id, label) in &items.1 {
                let _ = menu.append(&item(label, Some(MenuCmd::Sheet(*id))));
            }
            let _ = menu.append(&PredefinedMenuItem::separator());
            let _ = menu.append(&item("Open hub page", Some(MenuCmd::HubPage)));
            let _ = menu.append(&item("Settings…", Some(MenuCmd::Settings)));
            let _ = menu.append(&item("Quit Lockdown", Some(MenuCmd::Quit)));
            self.icon.set_menu(Some(Box::new(menu)));
            self.items = Some(items);
        }
    }

    fn icon(
        online: bool,
        highest: Option<lockdown_protocol::Level>,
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
