//! The Slint windows (`ui/*.slint`, compiled by build.rs) and how they're
//! put on screen.

slint::include_modules!();

use crate::platform::{self, Kind};
use slint::winit_030::winit::window::Window;
use slint::winit_030::WinitWindowAccessor;
use slint::{CloseRequestResponse, ComponentHandle};

/// A window on screen. Slint keeps a shown window alive until it's hidden,
/// so this hides it when dropped.
pub struct Shown<C: ComponentHandle>(pub C);

impl<C: ComponentHandle> Drop for Shown<C> {
    fn drop(&mut self) {
        let _ = self.0.hide();
    }
}

impl<C: ComponentHandle> std::ops::Deref for Shown<C> {
    type Target = C;
    fn deref(&self) -> &C {
        &self.0
    }
}

/// Shows a window at `[x, y, width, height]` (physical pixels), then gives
/// it its level and behaviour once the OS window exists.
pub fn show<C: ComponentHandle + 'static>(c: &C, kind: Kind, rect: Option<[i32; 4]>) {
    show_then(c, kind, rect, |_| {});
}

/// Like `show`, then runs `then` with the OS window.
pub fn show_then<C: ComponentHandle + 'static>(
    c: &C,
    kind: Kind,
    rect: Option<[i32; 4]>,
    then: impl FnOnce(&Window) + 'static,
) {
    if let Some([x, y, w, h]) = rect {
        c.window().set_position(slint::PhysicalPosition::new(x, y));
        c.window()
            .set_size(slint::PhysicalSize::new(w.max(1) as u32, h.max(1) as u32));
    }
    if matches!(kind, Kind::Takeover | Kind::Edge | Kind::Bar) {
        // Alt+F4 doesn't get rid of CODE RED or the frame; acking does.
        c.window()
            .on_close_requested(|| CloseRequestResponse::KeepWindowShown);
    }
    if let Err(e) = c.show() {
        tracing::warn!("couldn't show a window: {e}");
        return;
    }
    let weak = c.as_weak();
    let _ = slint::spawn_local(async move {
        let Some(c) = weak.upgrade() else { return };
        if let Ok(w) = c.window().winit_window().await {
            platform::decorate(&w, kind);
            then(&w);
        }
    });
}

/// Runs `f` with a window's OS window, if it has one.
pub fn with_os_window<C: ComponentHandle>(c: &C, f: impl FnOnce(&Window)) {
    c.window().with_winit_window(f);
}
