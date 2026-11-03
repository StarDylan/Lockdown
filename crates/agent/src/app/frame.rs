//! After an ack, until the alarm resolves: a frame around every monitor
//! that ignores clicks, and a slim top bar (D31; amber for Level 4, P10).
//! On Windows the bar is an AppBar; on macOS it floats under the menu bar
//! and can collapse to a small pill.

use super::view::{self, Frame as Color};
use super::{with_app, Monitor};
use crate::platform::{self, Kind};
use crate::settings::Settings;
use crate::ui::{self, Bar, Edge, Shown};
use lockdown_protocol::AgentAlarm;
use slint::Color as SColor;
use std::time::Duration;

const THICK: f64 = 6.0;
const BAR: f64 = 28.0;
const PILL: [f64; 2] = [200.0, 24.0];

#[derive(Default)]
pub struct Frame {
    key: Option<(Color, bool, Vec<Monitor>)>,
    edges: Vec<Shown<Edge>>,
    bars: Vec<Shown<Bar>>,
    ids: Vec<i64>,
    pill: bool,
    /// Updates "active 6 min" once a minute while the bar is up.
    tick: Option<slint::Timer>,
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
        self.key = None;
        self.tick = None;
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
            for m in mons {
                self.build(m, rgb(color));
            }
            self.key = Some(key);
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
    }

    fn build(&mut self, m: &Monitor, color: SColor) {
        let inset = platform::top_inset(m.scale);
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
            ui::show(
                &bar,
                Kind::Bar,
                Some([m.x + m.w - w - m.px(8.0), top + m.px(6.0), w, h]),
            );
            // With the bar collapsed, the frame closes along the top.
            self.edge(color, [m.x, top, m.w, t]);
            top + t
        } else {
            let h = m.px(BAR);
            let rect = [m.x, top, m.w, h];
            ui::show_then(&bar, Kind::Bar, Some(rect), move |w| {
                // Windows: reserve the strip so maximised windows fit below.
                let [x, y, bw, bh] = platform::appbar_add(w, rect);
                if [x, y, bw, bh] != rect {
                    use slint::winit_030::winit::dpi::{PhysicalPosition, PhysicalSize};
                    w.set_outer_position(PhysicalPosition::new(x, y));
                    let _ = w.request_inner_size(PhysicalSize::new(bw as u32, bh as u32));
                }
            });
            top + h
        };
        self.bars.push(Shown(bar));
        let side = m.y + m.h - below_bar;
        self.edge(color, [m.x, below_bar, t, side]);
        self.edge(color, [m.x + m.w - t, below_bar, t, side]);
        self.edge(color, [m.x, m.y + m.h - t, m.w, t]);
    }

    fn edge(&mut self, color: SColor, rect: [i32; 4]) {
        let e = Edge::new().expect("frame window");
        e.set_tint(color);
        ui::show(&e, Kind::Edge, Some(rect));
        self.edges.push(Shown(e));
    }
}
