//! Development builds on other systems: no special window handling.

use super::Kind;
use slint::winit_030::winit::window::Window;

pub const OS: &str = "other";

pub fn decorate_os(_w: &Window, _kind: Kind, _rect: Option<[i32; 4]>) {}

pub fn open_url_os(url: &str) -> std::io::Result<()> {
    std::process::Command::new("xdg-open")
        .arg(url)
        .spawn()
        .map(|_| ())
}

/// Space reserved at the top of each screen by the system (none here).
pub fn top_inset(_m: &crate::app::Monitor) -> i32 {
    0
}

pub fn appbar_add(_w: &Window, rect: [i32; 4]) -> [i32; 4] {
    rect
}

pub fn appbar_remove(_w: &Window) {}

/// Only Windows' taskbar climbs over always-on-top windows.
pub fn raise(_w: &Window) {}

pub fn unpin(_w: &Window) {}

/// CODE RED takes the keyboard on the monitor in use.
pub fn take_focus(w: &Window) {
    w.focus_window();
}

pub fn keep_focus(_w: &Window) {}

pub fn play(_wav: &'static [u8], _looped: bool) {}

pub fn stop() {}

pub fn configure_event_loop(_b: &mut slint::winit_030::EventLoopBuilder) {}
