//! Windows: the bar as an AppBar (it reserves its strip like a docked
//! taskbar, so maximised windows fit below it), the siren via PlaySound,
//! and keeping alert windows out of the taskbar.

use super::Kind;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::platform::windows::WindowExtWindows;
use slint::winit_030::winit::window::Window;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Media::Audio::{
    PlaySoundW, SND_ASYNC, SND_LOOP, SND_MEMORY, SND_NODEFAULT,
};
use windows_sys::Win32::UI::Shell::{
    SHAppBarMessage, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA,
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
pub fn top_inset(_scale: f64) -> i32 {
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

/// Registers the bar as an AppBar along the top of its monitor and
/// returns the strip Windows gave it, as `[x, y, width, height]`.
pub fn appbar_add(w: &Window, rect: [i32; 4]) -> [i32; 4] {
    let Some(h) = hwnd(w) else { return rect };
    let height = rect[3];
    let mut abd = appbar_data(h, rect);
    unsafe {
        SHAppBarMessage(ABM_NEW, &mut abd);
        SHAppBarMessage(ABM_QUERYPOS, &mut abd);
        abd.rc.bottom = abd.rc.top + height;
        SHAppBarMessage(ABM_SETPOS, &mut abd);
    }
    [
        abd.rc.left,
        abd.rc.top,
        abd.rc.right - abd.rc.left,
        abd.rc.bottom - abd.rc.top,
    ]
}

/// Gives the strip back. Must run before the bar's window goes away.
pub fn appbar_remove(w: &Window) {
    let Some(h) = hwnd(w) else { return };
    let mut abd = appbar_data(h, [0; 4]);
    unsafe {
        SHAppBarMessage(ABM_REMOVE, &mut abd);
    }
}

/// Loops the siren. The audio device is opened only while it plays.
pub fn sound_start() {
    let wav = crate::sound::siren();
    unsafe {
        PlaySoundW(
            wav.as_ptr().cast(),
            std::ptr::null_mut(),
            SND_MEMORY | SND_ASYNC | SND_LOOP | SND_NODEFAULT,
        );
    }
}

pub fn sound_stop() {
    unsafe {
        PlaySoundW(std::ptr::null(), std::ptr::null_mut(), 0);
    }
}
