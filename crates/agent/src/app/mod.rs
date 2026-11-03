//! The agent's state, on the UI thread. Messages from the hub, the tray,
//! the Stream Deck and the windows all land here; `render` then makes the
//! windows on screen match (creating and destroying them as needed).

mod alerts;
mod frame;
mod monitor;
mod sheets;
pub mod view;

pub use monitor::Monitor;

use crate::deck::Deck;
use crate::net::{self, Cmd, Event, Status};
use crate::settings::Settings;
use crate::tray::{self, MenuCmd, Tray};
use lockdown_protocol::{AgentAlarm, AgentMessage, DeckCommand, DeckMessage, HubMessage};
use std::cell::RefCell;
use std::collections::HashSet;

pub struct App {
    pub settings: Settings,
    net: net::Tx,
    deck: Deck,
    tray: Option<Tray>,
    status: Status,
    /// This computer's name and its person, from the hub's Welcome.
    me: Option<(String, String)>,
    /// Every active alarm, most severe first.
    alarms: Vec<AgentAlarm>,
    /// Alarms the hub has sent an alert for (a popup or takeover stays
    /// for these until this person acks or they resolve).
    alerted: HashSet<i64>,
    alerts: alerts::Alerts,
    frame: frame::Frame,
    sheets: sheets::Sheets,
    sent_showing: Option<Vec<i64>>,
    /// The device token, read from the keychain once at start.
    token: Option<String>,
    /// The monitors at the last render, for placing sheets.
    mons: Vec<Monitor>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the app. If the app is busy (a callback fired while it was
/// already running), `f` runs right after instead.
pub fn with_app(f: impl FnOnce(&mut App) + 'static) {
    APP.with(|cell| match cell.try_borrow_mut() {
        Ok(mut a) => {
            if let Some(a) = a.as_mut() {
                f(a);
            }
        }
        Err(_) => slint::Timer::single_shot(std::time::Duration::ZERO, move || with_app(f)),
    });
}

pub fn init(app: App) {
    APP.with(|cell| *cell.borrow_mut() = Some(app));
    with_app(|a| a.start());
}

impl App {
    pub fn new(settings: Settings, net: net::Tx, deck: Deck) -> App {
        App {
            settings,
            net,
            deck,
            tray: None,
            status: Status::NotSignedIn,
            me: None,
            alarms: vec![],
            alerted: HashSet::new(),
            alerts: Default::default(),
            frame: Default::default(),
            sheets: Default::default(),
            sent_showing: None,
            token: None,
            mons: vec![],
        }
    }

    fn start(&mut self) {
        let on_menu = |c: MenuCmd| {
            let _ = slint::invoke_from_event_loop(move || with_app(move |a| a.menu(c)));
        };
        match Tray::new(on_menu) {
            Ok(t) => self.tray = Some(t),
            Err(e) => tracing::warn!("no tray icon: {e:#}"),
        }
        self.token = crate::token::load();
        match self.token.clone() {
            Some(t) if !self.settings.hub_url.is_empty() => {
                let _ = self
                    .net
                    .send(Cmd::Connect(Some((self.settings.hub_url.clone(), t))));
            }
            _ => self.open_settings(),
        }
        self.changed();
    }

    pub fn on_net(&mut self, ev: Event) {
        match ev {
            Event::Status(s) => {
                if s == Status::SignInAgain && self.status != Status::SignInAgain {
                    self.open_settings();
                }
                self.status = s;
            }
            Event::Hub(HubMessage::Welcome {
                device_name,
                person_name,
                ..
            }) => self.me = Some((device_name, person_name)),
            Event::Hub(HubMessage::Snapshot { mut alarms }) => {
                alarms.sort_by_key(|a| (std::cmp::Reverse(a.level), a.fired_at));
                let live: HashSet<i64> = alarms.iter().map(|a| a.id).collect();
                self.alerted.retain(|id| live.contains(id));
                self.alarms = alarms;
            }
            Event::Hub(HubMessage::Alert { alarm }) => {
                self.alerted.insert(alarm.id);
                self.alerts.alert(&alarm, &self.settings);
                if let Some(a) = self.alarms.iter_mut().find(|a| a.id == alarm.id) {
                    *a = alarm;
                } else {
                    self.alarms.push(alarm);
                }
            }
            // net answers pings itself; nothing on screen changes.
            Event::Hub(HubMessage::Ping) => return,
        }
        self.changed();
    }

    pub fn menu(&mut self, c: MenuCmd) {
        match c {
            MenuCmd::Sheet(id) => self.open_sheet(id),
            MenuCmd::HubPage => self.open_hub("/"),
            MenuCmd::Settings => self.open_settings(),
            MenuCmd::Quit => {
                self.frame.close();
                self.alerts.close_all();
                crate::sound::stop();
                slint::quit_event_loop().ok();
            }
        }
    }

    pub fn on_deck(&mut self, c: DeckCommand) {
        match c {
            DeckCommand::Press { alarm_id } if self.sheets.sheet_for() == Some(alarm_id) => {
                self.sheets.confirm_open_sheet();
            }
            DeckCommand::Press { alarm_id } => self.open_sheet(alarm_id),
            DeckCommand::OpenList => {
                if let Some(id) = self.alarms.first().map(|a| a.id) {
                    self.open_sheet(id);
                }
            }
            DeckCommand::OpenAllClear { alarm_id } => {
                if let Some(id) = alarm_id.or(self.alarms.first().map(|a| a.id)) {
                    self.open_hub(&format!("/alarms/{id}/all-clear"));
                }
            }
            DeckCommand::OpenTestAlarm => self.open_hub("/settings#drill"),
        }
        self.changed();
    }

    pub fn alarm(&self, id: i64) -> Option<&AgentAlarm> {
        self.alarms.iter().find(|a| a.id == id)
    }

    /// A window of this logical size, centered on the main monitor.
    pub fn centered(&self, w: f64, h: f64) -> Option<crate::ui::Place> {
        let m = self.mons.iter().find(|m| m.primary).or(self.mons.first())?;
        let (w, h) = (m.px(w), m.px(h));
        Some(m.place([m.x + (m.w - w) / 2, m.y + (m.h - h) / 3, w, h]))
    }

    pub fn online(&self) -> bool {
        self.status == Status::Online
    }

    /// Sends an ack. Offline, it can't be sent, so the alert stays and
    /// says why.
    pub fn ack(&mut self, id: i64, note: String) -> Result<(), String> {
        if !self.online() {
            return Err("Not connected to the hub, so this can't be acknowledged yet. Lockdown keeps trying.".into());
        }
        let note = Some(note.trim().to_string()).filter(|n| !n.is_empty());
        let _ = self
            .net
            .send(Cmd::Send(AgentMessage::Ack { alarm_id: id, note }));
        // Show it straight away; the hub's next list confirms it.
        if let Some(a) = self.alarms.iter_mut().find(|a| a.id == id) {
            a.acked_by_me = true;
            a.my_ack_at = Some(crate::fmt::now_ms());
        }
        self.changed();
        Ok(())
    }

    /// Opens a hub page path (`/`, `/alarms/7`) in the browser.
    pub fn open_hub(&self, path: &str) {
        let hub = self.settings.hub_url.trim_end_matches('/');
        if !hub.is_empty() {
            crate::platform::open_url(&format!("{hub}{path}"));
        }
    }

    fn status_line(&self) -> String {
        match &self.status {
            Status::NotSignedIn => "Not signed in".into(),
            Status::Connecting => "Connecting…".into(),
            Status::Online => match &self.me {
                Some((device, person)) => format!("Online as {device} ({person})"),
                None => "Online".into(),
            },
            Status::Offline(why) => format!("Offline ({why}), retrying"),
            Status::SignInAgain => "Sign in again (this computer isn't linked)".into(),
        }
    }

    /// Something changed: update the tray, the Stream Deck and the windows.
    pub fn changed(&mut self) {
        let status = self.status_line();
        if let Some(t) = self.tray.as_mut() {
            t.update(&tray::Model {
                status: status.clone(),
                online: self.status == Status::Online,
                alarms: &self.alarms,
            });
        }
        self.deck.publish(DeckMessage::Status {
            online: self.online(),
            alarms: self.alarms.clone(),
            sheet_for: self.sheets.sheet_for(),
        });
        let signed_in = self.status != Status::SignInAgain
            && self.settings.device_id.is_some()
            && self.token.is_some();
        self.sheets.refresh(&self.alarms, &status, signed_in);
        // Windows need the monitors, which winit hands out only inside
        // the event loop.
        let _ = slint::winit_030::invoke_from_active_event_loop(|el| {
            let primary = el.primary_monitor();
            let mons: Vec<Monitor> = el
                .available_monitors()
                .map(|m| Monitor {
                    x: m.position().x,
                    y: m.position().y,
                    w: m.size().width as i32,
                    h: m.size().height as i32,
                    scale: m.scale_factor(),
                    primary: Some(&m) == primary.as_ref(),
                })
                .collect();
            with_app(move |a| a.render(&mons));
        });
    }

    fn render(&mut self, mons: &[Monitor]) {
        if mons.is_empty() {
            return;
        }
        self.mons = mons.to_vec();
        self.alerts.render(&self.alarms, &self.alerted, mons);
        self.frame.render(&self.alarms, &self.settings, mons);
        let mut showing = self.alerts.showing();
        showing.extend(self.frame.showing());
        showing.sort_unstable();
        showing.dedup();
        if self.sent_showing.as_ref() != Some(&showing) {
            let _ = self.net.send(Cmd::Send(AgentMessage::Showing {
                alarm_ids: showing.clone(),
            }));
            self.sent_showing = Some(showing);
        }
    }
}
