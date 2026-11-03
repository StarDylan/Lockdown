//! Windows: the bar as an AppBar (it reserves its strip like a docked
//! taskbar, so maximised windows fit below it), the siren via PlaySound,
//! and keeping alert windows out of the taskbar.

use super::Kind;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::platform::windows::WindowExtWindows;
use slint::winit_030::winit::window::Window;
use std::cell::RefCell;
use std::collections::HashMap;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Media::Audio::{
    PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT,
};
use windows_sys::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_GETTASKBARPOS, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS,
    APPBARDATA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
};

pub const OS: &str = "windows";

pub fn configure_event_loop(_b: &mut slint::winit_030::EventLoopBuilder) {}

fn hwnd(w: &Window) -> Option<HWND> {
    match w.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
        _ => None,
    }
}

pub fn decorate_os(w: &Window, kind: Kind) {
    if kind != Kind::Sheet {
        w.set_skip_taskbar(true);
    }
    // The frame and CODE RED cover the taskbar too.
    if matches!(kind, Kind::Edge | Kind::Bar | Kind::Takeover) {
        raise(w);
    }
}

pub fn open_url_os(url: &str) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
}

/// The taskbar sits at the bottom by default; nothing to skip at the top.
pub fn top_inset(_m: &crate::app::Monitor) -> i32 {
    0
}

fn appbar_data(h: HWND, rect: [i32; 4]) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: h,
        uCallbackMessage: 0,
        uEdge: ABE_TOP,
        rc: RECT {
            left: rect[0],
            top: rect[1],
            right: rect[0] + rect[2],
            bottom: rect[1] + rect[3],
        },
        lParam: 0,
    }
}

/// Where the taskbar ends, if it's docked along the top of this strip's
/// monitor.
fn taskbar_bottom(left: i32, right: i32, top: i32) -> Option<i32> {
    let mut abd = appbar_data(std::ptr::null_mut(), [0; 4]);
    if unsafe { SHAppBarMessage(ABM_GETTASKBARPOS, &mut abd) } == 0 {
        return None;
    }
    let r = abd.rc;
    let here = r.left < right && r.right > left && (r.top - top).abs() <= 1;
    (abd.uEdge == ABE_TOP && here).then_some(r.bottom)
}

/// Registers the bar as an AppBar along the top of its monitor, so
/// maximised windows fit below it, and returns where the bar goes, as
/// `[x, y, width, height]`: the very top of the monitor, or just below
/// the taskbar if that's docked at the top.
///
/// Windows would also put it below any other AppBar there, including the
/// strip of an agent that was killed without giving its strip back (as
/// stopping `cargo run` does). That left a gap above the bar, so the bar
/// takes the top regardless and the answer is only logged.
pub fn appbar_add(w: &Window, rect: [i32; 4]) -> [i32; 4] {
    let Some(h) = hwnd(w) else { return rect };
    let [x, y, width, height] = rect;
    let top = taskbar_bottom(x, x + width, y).unwrap_or(y);
    let want = [x, top, width, height];
    let mut abd = appbar_data(h, want);
    unsafe {
        SHAppBarMessage(ABM_NEW, &mut abd);
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        if abd.rc.top != top {
            tracing::warn!(
                "Windows offered the bar y={} instead of y={top}: another AppBar is \
                 at the top (a killed agent's strip goes when Explorer restarts)",
                abd.rc.top
            );
        }
        abd = appbar_data(h, want);
        SHAppBarMessage(ABM_SETPOS, &mut abd);
    }
    DOCKED.with(|d| d.borrow_mut().insert(h as isize, want));
    raise(w);
    tracing::info!("bar {h:?} docked at {want:?} (monitor strip {rect:?})");
    want
}

thread_local! {
    /// Where each docked bar belongs, so raising it also puts it back.
    static DOCKED: RefCell<HashMap<isize, [i32; 4]>> = RefCell::new(HashMap::new());
}

/// Puts a window back above the taskbar, which comes to the front of the
/// always-on-top windows whenever it's clicked.
/// A docked bar also goes back to its strip, in case anything moved it.
pub fn raise(w: &Window) {
    let Some(h) = hwnd(w) else { return };
    let docked = DOCKED.with(|d| d.borrow().get(&(h as isize)).copied());
    let (rect, keep) = match docked {
        Some(r) => (r, 0),
        None => ([0; 4], SWP_NOMOVE | SWP_NOSIZE),
    };
    unsafe {
        SetWindowPos(
            h,
            HWND_TOPMOST,
            rect[0],
            rect[1],
            rect[2],
            rect[3],
            keep | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

/// Gives the strip back. Must run before the bar's window goes away.
pub fn appbar_remove(w: &Window) {
    let Some(h) = hwnd(w) else { return };
    DOCKED.with(|d| d.borrow_mut().remove(&(h as isize)));
    let mut abd = appbar_data(h, [0; 4]);
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
    tracing::info!("bar {h:?} undocked");
}

/// Plays a WAV, replacing whatever was playing. The audio device is
/// opened only while it plays.
pub fn play(wav: &'static [u8], looped: bool) {
    // The WAV is static, so it outlives the asynchronous playback.
    let flags = SND_MEMORY | SND_ASYNC | SND_NODEFAULT | if looped { SND_LOOP } else { 0 };
    let ok = unsafe { PlaySoundW(wav.as_ptr().cast(), std::ptr::null_mut(), flags) };
    if ok == 0 {
        tracing::warn!("the alarm sound didn't start (no sound device?)");
    }
}

pub fn stop() {
    unsafe {
        PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
    }
}
