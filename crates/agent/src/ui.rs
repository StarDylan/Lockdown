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
        with_os_window(&self.0, platform::unpin);
        let _ = self.0.hide();
    }
}

impl<C: ComponentHandle> std::ops::Deref for Shown<C> {
    type Target = C;
    fn deref(&self) -> &C {
        &self.0
    }
}

/// Where a window goes: `[x, y, width, height]` in physical pixels, on a
/// monitor with this scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub rect: [i32; 4],
    pub scale: f64,
}

impl Place {
    /// macOS lays screens out in points and winit converts physical pixels
    /// with the scale of the screen the window is on now, so a Retina
    /// laptop beside a plain monitor would misplace windows. Points are the
    /// same on every screen there; Windows is physical pixels throughout.
    fn to_slint(self) -> (slint::WindowPosition, slint::WindowSize) {
        let [x, y, w, h] = self.rect;
        let (w, h) = (w.max(1), h.max(1));
        if cfg!(target_os = "macos") {
            let s = self.scale as f32;
            (
                slint::LogicalPosition::new(x as f32 / s, y as f32 / s).into(),
                slint::LogicalSize::new(w as f32 / s, h as f32 / s).into(),
            )
        } else {
            (
                slint::PhysicalPosition::new(x, y).into(),
                slint::PhysicalSize::new(w as u32, h as u32).into(),
            )
        }
    }
}

/// Moves a window that's already showing.
pub fn move_to(w: &slint::Window, p: Place) {
    let (pos, size) = p.to_slint();
    w.set_position(pos);
    w.set_size(size);
}

/// Shows a window at `place`, then gives it its level and behaviour once
/// the OS window exists.
pub fn show<C: ComponentHandle + 'static>(c: &C, kind: Kind, place: Option<Place>) {
    show_then(c, kind, place, |_| {});
}

/// Like `show`, then runs `then` with the OS window.
pub fn show_then<C: ComponentHandle + 'static>(
    c: &C,
    kind: Kind,
    place: Option<Place>,
    then: impl FnOnce(&Window) + 'static,
) {
    if let Some(p) = place {
        move_to(c.window(), p);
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
            // Closed while the OS window was being made (the frame was
            // rebuilt): don't dock or raise a window that's gone, or its
            // AppBar strip would stay reserved with nothing in it.
            if !c.window().is_visible() {
                return;
            }
            platform::decorate(&w, kind, place.map(|p| p.rect));
            then(&w);
        }
    });
}

/// Runs `f` with a window's OS window, if it has one.
pub fn with_os_window<C: ComponentHandle>(c: &C, f: impl FnOnce(&Window)) {
    c.window().with_winit_window(f);
}
