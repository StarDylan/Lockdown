//! The three alert styles a notification rule can pick (V7): banners in
//! the corner, hazard popups, and the CODE RED takeover on every monitor
//! with its siren. Each stays until the incident is acknowledged (by
//! anyone) or resolved.

use super::view::{self, Alerted};
use super::{with_app, Monitor};
use crate::platform::{self, Kind};
use crate::ui::{Popup, Shown, Takeover, Toast};
use crate::{fmt, ui};
use lockdown_protocol::{AgentIncident, IncidentStatus, Style};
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
    /// Popups the person hid; the incident stays in the tray list.
    hidden: HashSet<i64>,
    takeover: Option<(i64, Vec<Monitor>, Vec<Shown<Takeover>>)>,
    errors: HashMap<i64, String>,
    /// Windows: puts CODE RED back over the taskbar every few seconds,
    /// since clicking the taskbar brings it in front.
    raise: Option<slint::Timer>,
}

impl Alerts {
    /// The hub sent an alert for this incident. A repeat brings a hidden
    /// popup back.
    pub fn alert(&mut self, n: i64) {
        self.hidden.remove(&n);
    }

    pub fn set_error(&mut self, id: i64, e: String) {
        self.errors.insert(id, e);
    }

    pub fn hide_popup(&mut self, id: i64) {
        self.hidden.insert(id);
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
        list: &[AgentIncident],
        alerted: &HashMap<i64, Alerted>,
        mons: &[Monitor],
    ) {
        self.errors.retain(|n, _| alerted.contains_key(n));
        self.hidden.retain(|n| alerted.contains_key(n));
        let primary = mons.iter().find(|m| m.primary).unwrap_or(&mons[0]);

        // Banners, stacked in the corner. No close button and no timeout.
        let want: Vec<&AgentIncident> = view::with_style(alerted, Style::Banner)
            .into_iter()
            .map(|a| view::current(a, list))
            .collect();
        let shown = want.len().min(MAX_TOASTS);
        for (i, inc) in want.iter().take(shown).enumerate() {
            let more = if i + 1 == shown {
                want.len() - shown
            } else {
                0
            };
            if !self.toasts.iter().any(|(n, _)| *n == inc.number) {
                self.toasts.push((inc.number, Shown(toast(inc))));
            }
            let (_, t) = self.toasts.iter().find(|(n, _)| *n == inc.number).unwrap();
            // The same incident's banner can turn into its resolved one.
            t.set_colour(inc.colour() as i32);
            t.set_code(code(inc).into());
            t.set_resolved(inc.status == IncidentStatus::Resolved);
            t.set_more(more as i32);
            let e = self.errors.get(&inc.number).cloned().unwrap_or_default();
            t.set_error(e.into());
            place_toast(t, primary, i);
        }
        self.toasts
            .retain(|(n, _)| want.iter().take(shown).any(|i| i.number == *n));

        // Popups, until closed or hidden.
        let want: Vec<&AgentIncident> = view::with_style(alerted, Style::Popup)
            .into_iter()
            .map(|a| view::current(a, list))
            .filter(|i| !self.hidden.contains(&i.number))
            .collect();
        self.popups
            .retain(|(n, _)| want.iter().any(|i| i.number == *n));
        for (k, inc) in want.iter().enumerate() {
            if !self.popups.iter().any(|(n, _)| *n == inc.number) {
                let p = popup(inc);
                let (w, h) = (primary.px(480.0), primary.px(260.0));
                let off = primary.px(24.0 * k as f64);
                let at = [
                    primary.x + (primary.w - w) / 2 + off,
                    primary.y + (primary.h - h) / 3 + off,
                ];
                ui::show(&p, Kind::Alert, Some(primary.place([at[0], at[1], w, h])));
                self.popups.push((inc.number, Shown(p)));
            }
        }
        for (n, p) in &self.popups {
            p.set_error(self.errors.get(n).cloned().unwrap_or_default().into());
        }

        // The takeover: the worst one, on every monitor, until it's closed.
        let want = view::with_style(alerted, Style::Takeover)
            .into_iter()
            .next();
        match want {
            None => {
                if self.takeover.take().is_some() {
                    crate::sound::stop();
                }
                self.raise = None;
            }
            Some(a) => {
                let inc = view::current(a, list);
                let fresh = self
                    .takeover
                    .as_ref()
                    .is_none_or(|(n, m, _)| *n != inc.number || m != mons);
                if fresh {
                    let focus = focus_index(mons);
                    self.takeover = Some((
                        inc.number,
                        mons.to_vec(),
                        mons.iter()
                            .enumerate()
                            .map(|(i, m)| Shown(takeover(inc, m, i == focus)))
                            .collect(),
                    ));
                    if a.sound {
                        crate::sound::start();
                    } else {
                        crate::sound::stop();
                    }
                }
                if cfg!(windows) && self.raise.is_none() {
                    let t = slint::Timer::default();
                    t.start(slint::TimerMode::Repeated, RAISE_EVERY, || {
                        with_app(|a| a.alerts.raise_takeover())
                    });
                    self.raise = Some(t);
                }
                let e = self.errors.get(&inc.number).cloned().unwrap_or_default();
                for w in self.takeover.iter().flat_map(|t| &t.2) {
                    w.set_error(e.clone().into());
                }
            }
        }
    }
}

/// Runs an ack or resolve from an alert; offline, the alert says why.
fn act(n: i64, resolve: bool) {
    with_app(move |app| {
        if let Err(e) = app.act(n, resolve) {
            app.alerts.set_error(n, e);
            app.changed();
        }
    })
}

/// "EMERGENCY", "URGENT" or "CAN WAIT"; "RESOLVED" for a Resolved rule's
/// banner.
fn code(i: &AgentIncident) -> String {
    match i.status {
        IncidentStatus::Resolved => "RESOLVED".into(),
        _ => i.urgency.label().to_uppercase(),
    }
}

fn toast(i: &AgentIncident) -> Toast {
    let win = Toast::new().expect("toast window");
    win.set_heading(i.title.clone().into());
    win.set_detail(fmt::detail(i).into());
    win.set_colour(i.colour() as i32);
    win.set_code(code(i).into());
    win.set_resolved(i.status == IncidentStatus::Resolved);
    let n = i.number;
    win.on_ack(move || act(n, false));
    // A resolved incident has no sheet: its page instead.
    win.on_open(move || {
        with_app(move |app| match app.incident(n) {
            Some(_) => app.open_sheet(n),
            None => app.open_hub(&format!("/incidents/{n}")),
        })
    });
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

fn popup(i: &AgentIncident) -> Popup {
    let p = Popup::new().expect("popup window");
    p.set_heading(i.title.clone().into());
    p.set_detail(format!("Since {}", fmt::clock(i.created_at)).into());
    p.set_level_name(i.heading().to_uppercase().into());
    p.set_colour(i.colour() as i32);
    let n = i.number;
    p.on_ack(move || act(n, false));
    p.on_resolve(move || act(n, true));
    p.on_open_hub(move || with_app(move |app| app.open_hub(&format!("/incidents/{n}"))));
    p.on_hide_it(move || {
        with_app(move |app| {
            app.alerts.hide_popup(n);
            app.changed();
        })
    });
    p
}

/// CODE RED takes the keyboard on one monitor: the main one.
fn focus_index(mons: &[Monitor]) -> usize {
    mons.iter().position(|m| m.primary).unwrap_or(0)
}

fn takeover(i: &AgentIncident, m: &Monitor, focus: bool) -> Takeover {
    let t = Takeover::new().expect("takeover window");
    t.set_heading(i.title.clone().into());
    t.set_detail(
        format!(
            "{} since {}. Acknowledge to silence the alarm.",
            i.heading(),
            fmt::clock(i.created_at)
        )
        .into(),
    );
    t.set_beat(crate::sound::BEAT.as_millis() as i64);
    let n = i.number;
    t.on_understood(move || act(n, false));
    let place = Some(m.place([m.x, m.y, m.w, m.h]));
    // In front, so on Windows it covers the taskbar without a click.
    ui::show_then(&t, Kind::Takeover, place, move |w| {
        if focus {
            platform::take_focus(w);
        }
    });
    t
}
