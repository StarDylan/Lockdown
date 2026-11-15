//! Toasts (P-low and P-medium), hazard popups (P-high) and the CODE RED takeover (E)
//! on every monitor, with its sound. Each stays until this person
//! acknowledges it or the alarm resolves.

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

const RAISE_EVERY: Duration = Duration::from_secs(3);
/// More toasts than this are summed up on the last one.
const MAX_TOASTS: usize = 4;

#[derive(Default)]
pub struct Alerts {
    toasts: Vec<(i64, Shown<Toast>)>,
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
    /// The hub asked for an alert for this alarm. A repeat brings a
    /// hidden popup back.
    pub fn alert(&mut self, a: &AgentAlarm) {
        self.hidden.remove(&a.id);
    }

    pub fn set_error(&mut self, id: i64, e: String) {
        self.errors.insert(id, e);
    }

    pub fn hide_popup(&mut self, id: i64) {
        self.hidden.insert(id);
    }

    pub fn showing(&self) -> Vec<i64> {
        let mut v: Vec<i64> = self.toasts.iter().map(|t| t.0).collect();
        v.extend(self.popups.iter().map(|p| p.0));
        v.extend(self.takeover.as_ref().map(|t| t.0));
        v
    }

    /// Windows: CODE RED back over the taskbar, and the keyboard back to
    /// it if another app took it.
    fn raise_takeover(&self) {
        let Some((_, mons, wins)) = &self.takeover else {
            return;
        };
        for w in wins {
            ui::with_os_window(&**w, platform::raise);
        }
        if let Some(w) = wins.get(focus_index(mons)) {
            ui::with_os_window(&**w, platform::keep_focus);
        }
    }

    pub fn close_all(&mut self) {
        self.toasts.clear();
        self.popups.clear();
        self.takeover = None;
        self.raise = None;
    }

    pub fn render(
        &mut self,
        alarms: &[AgentAlarm],
        alerted: &HashSet<i64>,
        s: &Settings,
        mons: &[Monitor],
    ) {
        let find = |id: i64| alarms.iter().find(|a| a.id == id);
        self.errors.retain(|id, _| view::alert_stays(find(*id)));
        self.hidden.retain(|id| find(*id).is_some());
        let primary = mons.iter().find(|m| m.primary).unwrap_or(&mons[0]);

        // Toasts: P-low and P-medium alarms alerted here, until this person acks
        // or it resolves. There's no close button and no timeout.
        let want: Vec<&AgentAlarm> = alarms
            .iter()
            .filter(|a| alerted.contains(&a.id) && view::alert_for(a, s) == Alert::Toast)
            .collect();
        let shown = want.len().min(MAX_TOASTS);
        for (i, a) in want.iter().take(shown).enumerate() {
            let more = if i + 1 == shown {
                want.len() - shown
            } else {
                0
            };
            if !self.toasts.iter().any(|(id, _)| *id == a.id) {
                self.toasts.push((a.id, Shown(toast(a))));
            }
            let (_, t) = self.toasts.iter().find(|(id, _)| *id == a.id).unwrap();
            t.set_more(more as i32);
            t.set_error(self.errors.get(&a.id).cloned().unwrap_or_default().into());
            place_toast(t, primary, i);
        }
        self.toasts
            .retain(|(id, _)| want.iter().take(shown).any(|a| a.id == *id));

        // Popups: P-high alarms alerted here, until acked or resolved.
        let want: Vec<&AgentAlarm> = alarms
            .iter()
            .filter(|a| a.level == Level::High && alerted.contains(&a.id))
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

        // CODE RED: the oldest E alarm this person hasn't acked, on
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
                    let focus = focus_index(mons);
                    self.takeover = Some((
                        a.id,
                        mons.to_vec(),
                        mons.iter()
                            .enumerate()
                            .map(|(i, m)| Shown(takeover(a, m, i == focus)))
                            .collect(),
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

fn toast(a: &AgentAlarm) -> Toast {
    let win = Toast::new().expect("toast window");
    win.set_heading(a.title.clone().into());
    win.set_detail(fmt::detail(a).into());
    win.set_level(a.level.number() as i32);
    win.set_code(a.level.code().into());
    win.set_drill(a.is_drill);
    let id = a.id;
    win.on_ack(move || {
        with_app(move |app| {
            if let Err(e) = app.ack(id) {
                app.alerts.set_error(id, e);
                app.changed();
            }
        })
    });
    win.on_open(move || with_app(move |app| app.open_sheet(id)));
    win
}

/// Top right on macOS (under the menu bar), bottom right on Windows
/// (above the taskbar), stacked.
fn place_toast(win: &Toast, m: &Monitor, i: usize) {
    let (w, h, gap) = (m.px(380.0), m.px(112.0), m.px(12.0));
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
            if let Err(e) = app.ack(id) {
                app.alerts.set_error(id, e);
                app.changed();
            }
        })
    });
    p.on_hide_it(move || {
        with_app(move |app| {
            app.alerts.hide_popup(id);
            app.changed();
        })
    });
    p
}

/// CODE RED takes the keyboard on one monitor: the main one.
fn focus_index(mons: &[Monitor]) -> usize {
    mons.iter().position(|m| m.primary).unwrap_or(0)
}

fn takeover(a: &AgentAlarm, m: &Monitor, focus: bool) -> Takeover {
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
    t.on_understood(move || {
        with_app(move |app| {
            if let Err(e) = app.ack(id) {
                app.alerts.set_error(id, e);
                app.changed();
            }
        })
    });
    let place = Some(m.place([m.x, m.y, m.w, m.h]));
    // In front, so on Windows it covers the taskbar without a click.
    ui::show_then(&t, Kind::Takeover, place, move |w| {
        if focus {
            platform::take_focus(w);
        }
    });
    t
}
