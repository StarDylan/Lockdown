//! Idle time and screen lock on macOS, from CoreGraphics. No permission
//! prompt is needed for either.

use std::ffi::c_void;

type CFTypeRef = *const c_void;

const HID_SYSTEM_STATE: i32 = 1;
const ANY_INPUT_EVENT: u32 = u32::MAX;
const UTF8: u32 = 0x0800_0100;

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGEventSourceSecondsSinceLastEventType(state: i32, event_type: u32) -> f64;
    fn CGSessionCopyCurrentDictionary() -> CFTypeRef;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFStringCreateWithCString(alloc: CFTypeRef, s: *const u8, encoding: u32) -> CFTypeRef;
    fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFBooleanGetTypeID() -> usize;
    fn CFGetTypeID(v: CFTypeRef) -> usize;
    fn CFBooleanGetValue(b: CFTypeRef) -> u8;
    fn CFRelease(v: CFTypeRef);
}

pub fn idle_secs() -> Option<u64> {
    let s = unsafe { CGEventSourceSecondsSinceLastEventType(HID_SYSTEM_STATE, ANY_INPUT_EVENT) };
    (s.is_finite() && s >= 0.0).then_some(s as u64)
}

pub fn locked() -> bool {
    unsafe {
        let dict = CGSessionCopyCurrentDictionary();
        if dict.is_null() {
            // No GUI session (e.g. at the login window).
            return true;
        }
        let key = CFStringCreateWithCString(
            std::ptr::null(),
            c"CGSSessionScreenIsLocked".as_ptr().cast(),
            UTF8,
        );
        let v = CFDictionaryGetValue(dict, key);
        let locked =
            !v.is_null() && CFGetTypeID(v) == CFBooleanGetTypeID() && CFBooleanGetValue(v) != 0;
        CFRelease(key);
        CFRelease(dict);
        locked
    }
}
