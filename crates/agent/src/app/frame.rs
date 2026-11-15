//! After an ack, until the alarm resolves: a frame around every monitor
//! that ignores clicks, and a slim top bar (D31; amber for P-high, P10).
//! On Windows the bar is an AppBar; on macOS it floats under the menu bar
//! and can collapse to a small pill.

use super::view::{self, Frame as Color};
use super::{with_app, Monitor};
use crate::platform::{self, Kind};
use crate::settings::Settings;
use crate::ui::{self, Bar, Edge, Shown};
use lockdown_protocol::AgentAlarm;
use slint::Color as SColor;
use slint::ComponentHandle;
use std::time::Duration;

const THICK: f64 = 6.0;
const BAR: f64 = 28.0;
const PILL: [f64; 2] = [200.0, 24.0];
const RAISE_EVERY: Duration = Duration::from_secs(3);
/// Milliseconds after building when the frame is put back in place once
/// more. The windows are pinned as soon as they exist; these catch the
/// shell moving them while it reserves the bar's strip, which used to
/// leave the frame a little low until the next raise, a few seconds on.
const SETTLE: [u64; 2] = [150, 600];

/// A side of the frame, and the monitor it's on (by index).
struct Side {
    mon: usize,
    left: bool,
    win: Shown<Edge>,
}

#[derive(Default)]
pub struct Frame {
    key: Option<(Color, bool, Vec<Monitor>)>,
    /// Counts rebuilds, so a late AppBar answer for windows that have
    /// since gone is ignored.
    built: u64,
    edges: Vec<Shown<Edge>>,
    sides: Vec<Side>,
    bars: Vec<Shown<Bar>>,
    ids: Vec<i64>,
    pill: bool,
    /// Updates "active 6 min" once a minute while the bar is up.
    tick: Option<slint::Timer>,
    /// Windows: puts the frame back over the taskbar every few seconds,
    /// since clicking the taskbar brings it in front.
    raise: Option<slint::Timer>,
    /// Windows: right after building, puts every window back in its
    /// pinned place, in case reserving the bar's strip moved anything.
    settle: Vec<slint::Timer>,
}

fn rgb(c: Color) -> SColor {
    match c {
        Color::Amber => SColor::from_rgb_u8(0xc4, 0x52, 0x0c),
        _ => SColor::from_rgb_u8(0xd4, 0x11, 0x1e),
    }
}

impl Frame {
    pub fn showing(&self) -> Vec<i64> {
        self.ids.clone()
    }

    pub fn top(&self) -> Option<i64> {
        self.ids.first().copied()
    }

    pub fn toggle_pill(&mut self) {
        self.pill = cfg!(target_os = "macos") && !self.pill;
    }

    pub fn close(&mut self) {
        for b in self.bars.drain(..) {
            // Give the AppBar strip back before the window goes.
            ui::with_os_window(&*b, platform::appbar_remove);
        }
        self.edges.clear();
        self.sides.clear();
        self.key = None;
        self.tick = None;
        self.raise = None;
        self.settle.clear();
        self.ids.clear();
    }

    pub fn render(&mut self, alarms: &[AgentAlarm], s: &Settings, mons: &[Monitor]) {
        let (color, list) = view::framed(alarms, s);
        if color == Color::None {
            self.close();
            return;
        }
        let key = (color, self.pill, mons.to_vec());
        if self.key.as_ref() != Some(&key) {
            self.close();
            self.built += 1;
            for (i, m) in mons.iter().enumerate() {
                self.build(i, m, rgb(color));
            }
            self.key = Some(key);
            if cfg!(windows) {
                self.settle = SETTLE
                    .iter()
                    .map(|ms| {
                        let t = slint::Timer::default();
                        t.start(
                            slint::TimerMode::SingleShot,
                            Duration::from_millis(*ms),
                            || with_app(|a| a.frame.raise_all()),
                        );
                        t
                    })
                    .collect();
            }
        }
        self.ids = list.iter().map(|a| a.id).collect();
        let text = if self.pill {
            view::pill_text(&list)
        } else {
            view::bar_text(&list, crate::fmt::now_ms())
        };
        for b in &self.bars {
            b.set_text(text.clone().into());
        }
        if self.tick.is_none() {
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, Duration::from_secs(60), || {
                with_app(|a| a.changed())
            });
            self.tick = Some(t);
        }
        if cfg!(windows) && self.raise.is_none() {
            let t = slint::Timer::default();
            t.start(slint::TimerMode::Repeated, RAISE_EVERY, || {
                with_app(|a| a.frame.raise_all())
            });
            self.raise = Some(t);
        }
    }

    fn raise_all(&self) {
        let edges = self.edges.iter().chain(self.sides.iter().map(|s| &s.win));
        for e in edges {
            ui::with_os_window(&**e, platform::raise);
        }
        for b in &self.bars {
            ui::with_os_window(&**b, platform::raise);
        }
    }

    fn build(&mut self, mon: usize, m: &Monitor, color: SColor) {
        let inset = platform::top_inset(m);
        let top = m.y + inset;
        let bar = Bar::new().expect("bar window");
        bar.set_tint(color);
        bar.set_pill(self.pill);
        bar.set_can_collapse(cfg!(target_os = "macos"));
        bar.on_details(|| {
            with_app(|a| {
                if let Some(id) = a.frame.top() {
                    a.open_sheet(id);
                }
            })
        });
        bar.on_collapse(|| {
            with_app(|a| {
                a.frame.toggle_pill();
                a.changed();
            })
        });
        let t = m.px(THICK);
        let below_bar = if self.pill {
            let (w, h) = (m.px(PILL[0]), m.px(PILL[1]));
            let at = [m.x + m.w - w - m.px(8.0), top + m.px(6.0), w, h];
            ui::show(&bar, Kind::Bar, Some(m.place(at)));
            // With the bar collapsed, the frame closes along the top.
            let e = self.edge(color, m.place([m.x, top, m.w, t]));
            self.edges.push(e);
            top + t
        } else {
            let h = m.px(BAR);
            let rect = [m.x, top, m.w, h];
            let built = self.built;
            ui::show_then(&bar, Kind::Bar, Some(m.place(rect)), move |w| {
                // Windows: reserve the strip so maximised windows fit below.
                // It can come back lower, under a taskbar docked at the top
                // of that monitor; then the bar and the sides move to it.
                let got = platform::appbar_add(w, rect);
                if got != rect {
                    use slint::winit_030::winit::dpi::{PhysicalPosition, PhysicalSize};
                    let [x, y, bw, bh] = got;
                    w.set_outer_position(PhysicalPosition::new(x, y));
                    let _ = w.request_inner_size(PhysicalSize::new(bw as u32, bh as u32));
                    with_app(move |a| a.frame.fit_sides(built, mon, y + bh));
                }
            });
            top + h
        };
        self.bars.push(Shown(bar));
        for left in [true, false] {
            let win = self.edge(color, m.place(side_rect(m, left, below_bar)));
            self.sides.push(Side { mon, left, win });
        }
        let bottom = self.edge(color, m.place([m.x, m.y + m.h - t, m.w, t]));
        self.edges.push(bottom);
    }

    fn edge(&self, color: SColor, place: ui::Place) -> Shown<Edge> {
        let e = Edge::new().expect("frame window");
        e.set_tint(color);
        ui::show(&e, Kind::Edge, Some(place));
        Shown(e)
    }

    /// Starts a monitor's sides at `top`, where its bar really ended up.
    fn fit_sides(&mut self, built: u64, mon: usize, top: i32) {
        let Some((_, _, mons)) = &self.key else {
            return;
        };
        let Some(m) = mons.get(mon) else { return };
        if built != self.built {
            return;
        }
        for s in self.sides.iter().filter(|s| s.mon == mon) {
            ui::move_to(s.win.window(), m.place(side_rect(m, s.left, top)));
        }
    }
}

fn side_rect(m: &Monitor, left: bool, top: i32) -> [i32; 4] {
    let t = m.px(THICK);
    let x = if left { m.x } else { m.x + m.w - t };
    [x, top, t, m.y + m.h - top]
}
