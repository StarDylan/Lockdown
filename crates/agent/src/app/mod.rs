//! The agent's state, on the UI thread. Messages from the hub, the tray,
//! the Stream Deck and the windows all land here; `render` then makes the
//! windows on screen match (creating and destroying them as needed), and
//! confirms each delivery with `shown` once its alert is up.

mod act;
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
use lockdown_protocol::{
    AgentIncident, AgentMessage, DeckCommand, DeckMessage, HubMessage, IncidentStatus,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use view::Alerted;

pub struct App {
    pub settings: Settings,
    net: net::Tx,
    deck: Deck,
    tray: Option<Tray>,
    status: Status,
    /// This computer's name and its person, from the hub's Welcome.
    me: Option<(String, String)>,
    /// Every open incident, worst first.
    incidents: Vec<AgentIncident>,
    /// The alerts the hub sent here, by incident, until they're closed.
    alerted: HashMap<i64, Alerted>,
    /// Incidents shown here as a takeover and since closed: the frame and
    /// bar stay for them until they resolve (D31).
    framed: HashSet<i64>,
    /// Deliveries to confirm with `shown` once they're on screen.
    unconfirmed: Vec<u64>,
    alerts: alerts::Alerts,
    frame: frame::Frame,
    sheets: sheets::Sheets,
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
            incidents: vec![],
            alerted: HashMap::new(),
            framed: HashSet::new(),
            unconfirmed: vec![],
            alerts: Default::default(),
            frame: Default::default(),
            sheets: Default::default(),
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
            Event::Hub(HubMessage::Snapshot { mut incidents }) => {
                incidents.sort_by_key(|i| i.rank());
                self.alerted.retain(|_, a| view::alert_stays(a, &incidents));
                self.framed
                    .retain(|n| incidents.iter().any(|i| i.number == *n));
                self.incidents = incidents;
            }
            Event::Hub(HubMessage::Notify {
                incident,
                style,
                sound,
                delivery,
            }) => {
                let n = incident.number;
                self.alerts.alert(n);
                self.unconfirmed.push(delivery);
                if incident.status == IncidentStatus::Resolved {
                    self.told_resolved(incident);
                    return self.changed();
                }
                // A second rule for the same incident: the stronger style wins.
                let style = self.alerted.get(&n).map_or(style, |a| a.style.max(style));
                let sound = sound || self.alerted.get(&n).is_some_and(|a| a.sound);
                if !self.incidents.iter().any(|i| i.number == n) {
                    self.incidents.push(incident.clone());
                    self.incidents.sort_by_key(|i| i.rank());
                }
                self.alerted.insert(
                    n,
                    Alerted {
                        incident,
                        style,
                        sound,
                    },
                );
            }
            Event::Hub(HubMessage::Close { incident }) => self.close(incident),
            // net answers pings itself; nothing on screen changes.
            Event::Hub(HubMessage::Ping) => return,
        }
        self.changed();
    }

    pub fn menu(&mut self, c: MenuCmd) {
        match c {
            MenuCmd::Sheet(id) => self.open_sheet(id),
            MenuCmd::HubPage => self.open_hub("/incidents"),
            MenuCmd::Settings => self.open_settings(),
            MenuCmd::Quit => {
                self.frame.close();
                self.alerts.close_all();
                crate::sound::stop();
                slint::quit_event_loop().ok();
            }
        }
    }

    /// The Stream Deck's status key: the sheet for the worst open incident
    /// (the list is sorted that way).
    pub fn on_deck(&mut self, c: DeckCommand) {
        match c {
            DeckCommand::OpenList => {
                if let Some(n) = self.incidents.first().map(|i| i.number) {
                    self.open_sheet(n);
                }
            }
        }
        self.changed();
    }

    pub fn incident(&self, n: i64) -> Option<&AgentIncident> {
        self.incidents.iter().find(|i| i.number == n)
    }

    pub fn online(&self) -> bool {
        self.status == Status::Online
    }

    /// Opens a hub page path (`/incidents`, `/incidents/1041`) in the browser.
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
                incidents: &self.incidents,
            });
        }
        self.deck
            .publish(DeckMessage::status(self.online(), &self.incidents));
        let signed_in = self.status != Status::SignInAgain
            && self.settings.device_id.is_some()
            && self.token.is_some();
        self.sheets.refresh(&self.incidents, &status, signed_in);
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
        self.alerts.render(&self.incidents, &self.alerted, mons);
        let (colour, framed) = view::framed(&self.incidents, &self.framed);
        let framed: Vec<AgentIncident> = framed.into_iter().cloned().collect();
        self.frame.render(colour, &framed, mons);
        // Everything asked for is on screen now.
        for delivery in self.unconfirmed.drain(..) {
            let _ = self.net.send(Cmd::Send(AgentMessage::Shown { delivery }));
        }
    }
}
