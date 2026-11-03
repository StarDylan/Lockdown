//! macOS: window levels and Spaces behaviour through AppKit, the alarm
//! sound through NSSound, and no Dock icon.

use super::Kind;
use crate::app::Monitor;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{class, msg_send};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
use slint::winit_030::winit::window::Window;
use std::cell::RefCell;

pub const OS: &str = "macos";

const STATUS_LEVEL: isize = 25;
const SCREEN_SAVER_LEVEL: isize = 1000;
// canJoinAllSpaces | stationary | ignoresCycle | fullScreenAuxiliary
const ALL_SPACES: usize = (1 << 0) | (1 << 4) | (1 << 6) | (1 << 8);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NSRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

unsafe impl objc2::Encode for NSRect {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct(
        "CGRect",
        &[
            objc2::Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]),
            objc2::Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]),
        ],
    );
}

/// An accessory app: menu-bar icon only, no Dock icon or app menu.
pub fn configure_event_loop(b: &mut slint::winit_030::EventLoopBuilder) {
    b.with_activation_policy(ActivationPolicy::Accessory);
}

fn ns_window(w: &Window) -> Option<&AnyObject> {
    let RawWindowHandle::AppKit(h) = w.window_handle().ok()?.as_raw() else {
        return None;
    };
    let view: &AnyObject = unsafe { h.ns_view.cast::<AnyObject>().as_ref() };
    let win: *mut AnyObject = unsafe { msg_send![view, window] };
    unsafe { win.as_ref() }
}

/// Above other windows and on every Space, including over full-screen
/// apps; CODE RED goes above the menu bar and the Dock too.
pub fn decorate_os(w: &Window, kind: Kind, _rect: Option<[i32; 4]>) {
    let Some(win) = ns_window(w) else { return };
    let level = match kind {
        Kind::Takeover => SCREEN_SAVER_LEVEL,
        // Above CODE RED: a sheet is opened on purpose and is small.
        Kind::Sheet => SCREEN_SAVER_LEVEL + 1,
        _ => STATUS_LEVEL,
    };
    unsafe {
        if matches!(kind, Kind::Takeover | Kind::Sheet) {
            // An accessory app isn't active until asked, so typing would
            // go to the app in front.
            let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            if let Some(app) = app.as_ref() {
                let _: () = msg_send![app, activateIgnoringOtherApps: true];
            }
        }
        let _: () = msg_send![win, setLevel: level];
        let _: () = msg_send![win, setCollectionBehavior: ALL_SPACES];
        let _: () = msg_send![win, setHidesOnDeactivate: false];
        // The window was ordered in before it could join every Space, so
        // over a full-screen app it went to the desktop's Space. Ordering
        // it in again puts it on the Space in front.
        let visible: bool = msg_send![win, isVisible];
        if visible {
            let _: () = msg_send![win, orderFrontRegardless];
        }
    }
}

pub fn open_url_os(url: &str) -> std::io::Result<()> {
    std::process::Command::new("/usr/bin/open")
        .arg(url)
        .spawn()
        .map(|_| ())
}

/// The height of the menu bar on this monitor (taller on a notched
/// MacBook, none when it hides itself), in physical pixels, so the bar and
/// toasts sit below it.
pub fn top_inset(m: &Monitor) -> i32 {
    let s = m.scale;
    // winit's monitor is top-left based; NSScreen's frame is bottom-left
    // based from the bottom of the first screen. Both are in points.
    let want = [m.x as f64 / s, m.y as f64 / s, m.w as f64 / s];
    unsafe {
        let screens: *mut AnyObject = msg_send![class!(NSScreen), screens];
        let Some(screens) = screens.as_ref() else {
            return m.px(25.0);
        };
        let count: usize = msg_send![screens, count];
        let mut first_h = 0.0;
        for i in 0..count {
            let screen: *mut AnyObject = msg_send![screens, objectAtIndex: i];
            let Some(screen) = screen.as_ref() else {
                continue;
            };
            let frame: NSRect = msg_send![screen, frame];
            if i == 0 {
                first_h = frame.h;
            }
            let top = first_h - (frame.y + frame.h);
            let near = |a: f64, b: f64| (a - b).abs() < 1.0;
            if near(frame.x, want[0]) && near(top, want[1]) && near(frame.w, want[2]) {
                let visible: NSRect = msg_send![screen, visibleFrame];
                let inset = (frame.y + frame.h) - (visible.y + visible.h);
                return m.px(inset.max(0.0));
            }
        }
    }
    m.px(25.0)
}

/// macOS can't reserve screen space, so the bar just floats.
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

thread_local! {
    static SOUND: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Plays a WAV, replacing whatever was playing. The audio device is
/// opened only while it plays.
pub fn play(wav: &'static [u8], looped: bool) {
    stop();
    unsafe {
        let data: *mut AnyObject = msg_send![class!(NSData), dataWithBytes: wav.as_ptr().cast::<std::ffi::c_void>(), length: wav.len()];
        let alloc: *mut AnyObject = msg_send![class!(NSSound), alloc];
        let sound: *mut AnyObject = msg_send![alloc, initWithData: data];
        let Some(sound) = Retained::from_raw(sound) else {
            tracing::warn!("NSSound couldn't read the alarm sound");
            return;
        };
        let _: () = msg_send![&*sound, setLoops: looped];
        let playing: bool = msg_send![&*sound, play];
        if !playing {
            tracing::warn!("the alarm sound didn't start (no sound device?)");
        }
        SOUND.with(|s| *s.borrow_mut() = Some(sound));
    }
}

pub fn stop() {
    SOUND.with(|s| {
        if let Some(sound) = s.borrow_mut().take() {
            let _: bool = unsafe { msg_send![&*sound, stop] };
        }
    });
}
