//! macOS: window levels and Spaces behaviour through AppKit, the alarm
//! sound through NSSound, and no Dock icon.

use super::Kind;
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
pub fn decorate_os(w: &Window, kind: Kind) {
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
    }
}

pub fn open_url_os(url: &str) -> std::io::Result<()> {
    std::process::Command::new("/usr/bin/open")
        .arg(url)
        .spawn()
        .map(|_| ())
}

/// The menu bar's height in physical pixels, so the bar sits below it.
pub fn top_inset(scale: f64) -> i32 {
    unsafe {
        let screen: *mut AnyObject = msg_send![class!(NSScreen), mainScreen];
        let Some(screen) = screen.as_ref() else {
            return (25.0 * scale) as i32;
        };
        let frame: NSRect = msg_send![screen, frame];
        let visible: NSRect = msg_send![screen, visibleFrame];
        let inset = (frame.y + frame.h) - (visible.y + visible.h);
        (inset.max(0.0) * scale).round() as i32
    }
}

/// macOS can't reserve screen space, so the bar just floats.
pub fn appbar_add(_w: &Window, rect: [i32; 4]) -> [i32; 4] {
    rect
}

pub fn appbar_remove(_w: &Window) {}

thread_local! {
    static SOUND: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Loops the siren. The audio device is opened only while it plays.
pub fn sound_start() {
    SOUND.with(|s| {
        if s.borrow().is_some() {
            return;
        }
        let wav = crate::sound::siren();
        unsafe {
            let data: *mut AnyObject =
                msg_send![class!(NSData), dataWithBytes: wav.as_ptr().cast::<std::ffi::c_void>(), length: wav.len()];
            let alloc: *mut AnyObject = msg_send![class!(NSSound), alloc];
            let sound: *mut AnyObject = msg_send![alloc, initWithData: data];
            let Some(sound) = Retained::from_raw(sound) else { return };
            let _: () = msg_send![&*sound, setLoops: true];
            let _: bool = msg_send![&*sound, play];
            *s.borrow_mut() = Some(sound);
        }
    });
}

pub fn sound_stop() {
    SOUND.with(|s| {
        if let Some(sound) = s.borrow_mut().take() {
            let _: bool = unsafe { msg_send![&*sound, stop] };
        }
    });
}
