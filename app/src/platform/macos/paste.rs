//! Hands something to the app that had the keyboard before the panel.

// spec: docs/specs/other-apps.md

use super::panel;
use navgator_core::{plugin::Hand, problem::Problem};
use navgator_local::access;
use objc2::{rc::autoreleasepool, runtime::ProtocolObject};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardTypePNG, NSPasteboardTypeString, NSPasteboardWriting,
};
use objc2_foundation::{NSArray, NSData, NSString, NSURL};
use std::{
    ffi::c_void,
    ptr, thread,
    time::{Duration, Instant},
};

/// The panel fades and hides within this time.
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
    write(what)?;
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

fn write(what: &Hand) -> Result<(), Problem> {
    let refused = || Problem::new("macOS did not take it for the clipboard").try_again();
    autoreleasepool(|_| {
        let board = NSPasteboard::generalPasteboard();
        let done = match what {
            Hand::Text(text) => {
                board.clearContents();
                // SAFETY: the type is a constant of AppKit.
                board
                    .setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
            }
            Hand::Secret(text) => {
                board.clearContents();
                let mark = NSString::from_str("org.nspasteboard.ConcealedType");
                board.setString_forType(&NSString::from_str(""), &mark);
                // SAFETY: the type is a constant of AppKit.
                board
                    .setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
            }
            Hand::Files(paths) => {
                let gone = paths.iter().find(|path| !std::path::Path::new(path).exists());
                if let Some(gone) = gone {
                    return Err(Problem::new("The file is gone").because(gone));
                }
                let urls = paths
                    .iter()
                    .map(|path| {
                        let url = NSURL::fileURLWithPath(&NSString::from_str(path));
                        ProtocolObject::<dyn NSPasteboardWriting>::from_retained(url)
                    })
                    .collect::<Vec<_>>();
                board.clearContents();
                board.writeObjects(&NSArray::from_retained_slice(&urls))
            }
            Hand::Picture(path) => {
                let bytes = std::fs::read(path)
                    .map_err(|error| Problem::new("The picture is gone").because(error))?;
                board.clearContents();
                // SAFETY: the type is a constant of AppKit.
                board.setData_forType(Some(&NSData::with_bytes(&bytes)), unsafe {
                    NSPasteboardTypePNG
                })
            }
        };
        done.then_some(()).ok_or_else(refused)
    })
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
