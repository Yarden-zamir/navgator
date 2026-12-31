//! Hands something to the app that had the keyboard before the panel.

// spec: docs/specs/other-apps.md

use super::panel;
use navgator_core::{plugin::Hand, problem::Problem};
use navgator_mac::{access, board};
use std::{
    ffi::c_void,
    ptr, thread,
    time::{Duration, Instant},
};

/// The panel hides within this time.
const PATIENCE: Duration = Duration::from_secs(2);
/// The other app needs a moment to notice that it has the keyboard again.
const SETTLE: Duration = Duration::from_millis(60);
const KEY_V: u16 = 9;
const COMMAND: u64 = 1 << 20;
/// Where keys of a keyboard come in.
const HID: u32 = 0;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventCreateKeyboardEvent(source: *const c_void, key: u16, down: bool) -> *mut c_void;
    fn CGEventSetFlags(event: *mut c_void, flags: u64);
    fn CGEventPost(tap: u32, event: *mut c_void);
    fn CFRelease(what: *const c_void);
}

/// Put it on the clipboard. With `paste`, press Cmd+V for the user as soon as
/// the panel is gone. Without the permission it stays a copy, and says so.
pub fn hand(what: &Hand, paste: bool) -> Result<String, Problem> {
    board::write(what)?;
    if !paste {
        return Ok("Copied".to_string());
    }
    if !access::is_allowed(false) {
        // The question of macOS can bring events of its own, and this is in the
        // middle of one.
        thread::spawn(|| access::is_allowed(true));
        return Err(Problem::new("Copied, but not pasted").because(
            "macOS lets an app paste into others only after you allow it: \
             System Settings, Privacy & Security, Accessibility. If it is on there already, remove \
             it from the list and add it again. Until then, press \u{2318}V yourself.",
        ));
    }
    thread::spawn(|| {
        let start = Instant::now();
        while panel::is_up() {
            if start.elapsed() > PATIENCE {
                // It stayed for a reason, and the keys would go to the panel.
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        thread::sleep(SETTLE);
        press_paste();
    });
    Ok(String::new())
}

fn press_paste() {
    for down in [true, false] {
        // SAFETY: a null source is allowed, and the event is released once.
        unsafe {
            let event = CGEventCreateKeyboardEvent(ptr::null(), KEY_V, down);
            if event.is_null() {
                return;
            }
            CGEventSetFlags(event, COMMAND);
            CGEventPost(HID, event);
            CFRelease(event);
        }
    }
}
