//! Toasts (Levels 2-3), hazard popups (Level 4) and the CODE RED takeover
//! (Level 5) on every monitor, with its sound.

use super::view::{self, Alert};
use super::{with_app, Monitor};
use crate::platform::{self, Kind};
use crate::settings::Settings;
use crate::ui::{Popup, Shown, Takeover, Toast};
use crate::{fmt, ui};
use lockdown_protocol::{AgentAlarm, Level};
use slint::ComponentHandle;
use std::collections::{HashMap, HashSet};
use std::time::Duration;

/// Toasts go away on their own, like the system's.
const TOAST_FOR: Duration = Duration::from_secs(15);
const RAISE_EVERY: Duration = Duration::from_secs(3);

struct ToastWin {
    id: i64,
    win: Shown<Toast>,
    _timer: slint::Timer,
}

#[derive(Default)]
pub struct Alerts {
    toasts: Vec<ToastWin>,
    pending_toasts: Vec<i64>,
    popups: Vec<(i64, Shown<Popup>)>,
    /// Popups the person hid; the alarm stays in the tray list.
    hidden: HashSet<i64>,
    takeover: Option<(i64, Vec<Monitor>, Vec<Shown<Takeover>>)>,
    errors: HashMap<i64, String>,
    /// Windows: puts CODE RED back over the taskbar every few seconds,
    /// since clicking the taskbar brings it in front.
    raise: Option<slint::Timer>,
}

impl Alerts {
    /// The hub asked for an alert for this alarm.
    pub fn alert(&mut self, a: &AgentAlarm, s: &Settings) {
        match view::alert_for(a, s) {
            Alert::Toast => {
                if !self.toasts.iter().any(|t| t.id == a.id) && !self.pending_toasts.contains(&a.id)
                {
                    self.pending_toasts.push(a.id);
                }
            }
            // A repeat brings a hidden popup back.
            Alert::Popup => {
                self.hidden.remove(&a.id);
            }
            Alert::Takeover | Alert::None => {}
        }
    }

    pub fn set_error(&mut self, id: i64, e: String) {
        self.errors.insert(id, e);
    }

    pub fn dismiss_toast(&mut self, id: i64) {
        self.toasts.retain(|t| t.id != id);
    }

    pub fn hide_popup(&mut self, id: i64) {
        self.hidden.insert(id);
    }

    pub fn showing(&self) -> Vec<i64> {
        let mut v: Vec<i64> = self.toasts.iter().map(|t| t.id).collect();
        v.extend(self.popups.iter().map(|p| p.0));
        v.extend(self.takeover.as_ref().map(|t| t.0));
        v
    }

    fn raise_takeover(&self) {
        for w in self.takeover.iter().flat_map(|t| &t.2) {
            ui::with_os_window(&**w, platform::raise);
        }
    }

    pub fn close_all(&mut self) {
        self.toasts.clear();
        self.popups.clear();
        self.takeover = None;
        self.raise = None;
    }

    pub fn render(&mut self, alarms: &[AgentAlarm], alerted: &HashSet<i64>, mons: &[Monitor]) {
        let find = |id: i64| alarms.iter().find(|a| a.id == id);
        self.errors.retain(|id, _| view::alert_stays(find(*id)));
        self.hidden.retain(|id| find(*id).is_some());

        // Toasts: gone once acked or resolved.
        self.toasts.retain(|t| view::alert_stays(find(t.id)));
        for id in std::mem::take(&mut self.pending_toasts) {
            if let Some(a) = find(id) {
                self.toasts.push(toast(a));
            }
        }
        let primary = mons.iter().find(|m| m.primary).unwrap_or(&mons[0]);
        for (i, t) in self.toasts.iter().enumerate() {
            place_toast(&t.win, primary, i);
        }

        // Popups: Level 4 alarms alerted here, until acked or resolved.
        let want: Vec<&AgentAlarm> = alarms
            .iter()
            .filter(|a| a.level == Level::Critical && alerted.contains(&a.id))
            .filter(|a| view::alert_stays(Some(a)) && !self.hidden.contains(&a.id))
            .collect();
        self.popups
            .retain(|(id, _)| want.iter().any(|a| a.id == *id));
        for (i, a) in want.iter().enumerate() {
            if !self.popups.iter().any(|(id, _)| *id == a.id) {
                let p = popup(a);
                let (w, h) = (primary.px(480.0), primary.px(250.0));
                let off = primary.px(24.0 * i as f64);
                let at = [
                    primary.x + (primary.w - w) / 2 + off,
                    primary.y + (primary.h - h) / 3 + off,
                ];
                ui::show(&p, Kind::Alert, Some(primary.place([at[0], at[1], w, h])));
                self.popups.push((a.id, Shown(p)));
            }
        }
        for (id, p) in &self.popups {
            p.set_error(self.errors.get(id).cloned().unwrap_or_default().into());
        }

        // CODE RED: the oldest Level 5 alarm this person hasn't acked, on
        // every monitor, until they ack it or it resolves. (An `alert` for
        // a held one still shows it: the hub decided to send it.)
        let want = alarms
            .iter()
            .filter(|a| {
                view::takes_over(a)
                    || (a.level == Level::Emergency
                        && alerted.contains(&a.id)
                        && view::alert_stays(Some(a)))
            })
            .min_by_key(|a| a.fired_at);
        match want {
            None => {
                if self.takeover.take().is_some() {
                    crate::sound::stop();
                }
                self.raise = None;
            }
            Some(a) => {
                let fresh = self
                    .takeover
                    .as_ref()
                    .is_none_or(|(id, m, _)| *id != a.id || m != mons);
                if fresh {
                    self.takeover = Some((
                        a.id,
                        mons.to_vec(),
                        mons.iter().map(|m| Shown(takeover(a, m))).collect(),
                    ));
                    crate::sound::start();
                }
                if cfg!(windows) && self.raise.is_none() {
                    let t = slint::Timer::default();
                    t.start(slint::TimerMode::Repeated, RAISE_EVERY, || {
                        with_app(|a| a.alerts.raise_takeover())
                    });
                    self.raise = Some(t);
                }
                let e = self.errors.get(&a.id).cloned().unwrap_or_default();
                for w in self.takeover.iter().flat_map(|t| &t.2) {
                    w.set_error(e.clone().into());
                }
            }
        }
    }
}

fn toast(a: &AgentAlarm) -> ToastWin {
    let win = Toast::new().expect("toast window");
    win.set_heading(a.title.clone().into());
    win.set_detail(fmt::detail(a).into());
    win.set_level(a.level.number() as i32);
    win.set_drill(a.is_drill);
    let id = a.id;
    win.on_open(move || {
        with_app(move |app| {
            app.alerts.dismiss_toast(id);
            app.open_sheet(id);
        })
    });
    win.on_dismiss(move || {
        with_app(move |app| {
            app.alerts.dismiss_toast(id);
            app.changed();
        })
    });
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::SingleShot, TOAST_FOR, move || {
        with_app(move |app| {
            app.alerts.dismiss_toast(id);
            app.changed();
        })
    });
    ToastWin {
        id,
        win: Shown(win),
        _timer: timer,
    }
}

/// Top right on macOS (under the menu bar), bottom right on Windows
/// (above the taskbar), stacked.
fn place_toast(win: &Toast, m: &Monitor, i: usize) {
    let (w, h, gap) = (m.px(360.0), m.px(92.0), m.px(12.0));
    let x = m.x + m.w - w - gap;
    let step = (h + gap) * i as i32;
    let y = if cfg!(target_os = "macos") {
        m.y + platform::top_inset(m) + gap + step
    } else {
        m.y + m.h - m.px(56.0) - h - step
    };
    let place = m.place([x, y, w, h]);
    if win.window().is_visible() {
        ui::move_to(win.window(), place);
    } else {
        ui::show(win, Kind::Alert, Some(place));
    }
}

fn popup(a: &AgentAlarm) -> Popup {
    let p = Popup::new().expect("popup window");
    p.set_heading(a.title.clone().into());
    p.set_detail(format!("Since {}", fmt::clock(a.fired_at)).into());
    p.set_level_name(a.level.to_string().to_uppercase().into());
    p.set_drill(a.is_drill);
    let id = a.id;
    p.on_ack(move || {
        with_app(move |app| {
            if let Err(e) = app.ack(id, String::new()) {
                app.alerts.set_error(id, e);
                app.changed();
            }
        })
    });
    p.on_ack_with_note(move || with_app(move |app| app.open_sheet(id)));
    p.on_hide_it(move || {
        with_app(move |app| {
            app.alerts.hide_popup(id);
            app.changed();
        })
    });
    p
}

fn takeover(a: &AgentAlarm, m: &Monitor) -> Takeover {
    let t = Takeover::new().expect("takeover window");
    t.set_heading(a.title.clone().into());
    t.set_detail(
        format!(
            "{} since {}. Acknowledge to silence the alarm on this computer.",
            a.level,
            fmt::clock(a.fired_at)
        )
        .into(),
    );
    t.set_drill(a.is_drill);
    t.set_beat(crate::sound::BEAT.as_millis() as i64);
    let id = a.id;
    t.on_understood(move |note| {
        let note = note.to_string();
        with_app(move |app| {
            if let Err(e) = app.ack(id, note) {
                app.alerts.set_error(id, e);
                app.changed();
            }
        })
    });
    ui::show(&t, Kind::Takeover, Some(m.place([m.x, m.y, m.w, m.h])));
    t
}
