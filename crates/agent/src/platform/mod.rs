//! Everything that differs between macOS and Windows: window levels and
//! click-through, the Windows AppBar, the alarm sound, opening the browser.

use slint::winit_030::winit::window::Window;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;
#[cfg(not(any(windows, target_os = "macos")))]
mod other;
#[cfg(not(any(windows, target_os = "macos")))]
pub use other::*;

/// What kind of window, for its level and behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Toast and hazard popup: on top, out of the taskbar.
    Alert,
    /// CODE RED: above everything, including full-screen apps.
    Takeover,
    /// A side of the frame: on top, ignores clicks.
    Edge,
    /// The top bar.
    Bar,
    /// A sheet or Settings: an ordinary window that takes the focus.
    Sheet,
}

/// Applies the kind's level and behaviour once the window exists. `rect`
/// is where it was placed, in physical pixels: on Windows the frame and
/// CODE RED are pinned there, so nothing can leave them off by a few
/// pixels until the next raise. CODE RED takes the focus separately
/// (`take_focus`), on one monitor only.
pub fn decorate(w: &Window, kind: Kind, rect: Option<[i32; 4]>) {
    if kind == Kind::Edge {
        let _ = w.set_cursor_hittest(false);
    }
    decorate_os(w, kind, rect);
    if kind == Kind::Sheet {
        w.focus_window();
    }
}

/// Opens a page in the default browser.
pub fn open_url(url: &str) {
    if let Err(e) = open_url_os(url) {
        tracing::warn!("couldn't open {url}: {e}");
    }
}
