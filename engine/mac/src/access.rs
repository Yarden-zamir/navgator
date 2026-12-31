//! The part of the accessibility interface of macOS that we use, in a
//! safe shape: the windows and the menus of other apps.
//!
//! Every question goes to the other app and waits for it, so an app that hangs
//! gets little time. Without the permission of the user all answers are empty.

// spec: docs/specs/other-apps.md

use navgator_core::problem::Problem;
use objc2::rc::Retained;
use objc2_app_kit::NSRunningApplication;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};
use std::{ffi::c_void, ptr};

type Ref = *const c_void;

/// For one answer of an app, in seconds.
const PATIENCE: f32 = 0.25;
const POINT: u32 = 1;
const SIZE: u32 = 2;
const DONE: i32 = 0;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pair {
    pub x: f64,
    pub y: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    static kAXTrustedCheckOptionPrompt: *const NSString;
    fn AXIsProcessTrustedWithOptions(options: Ref) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCreateSystemWide() -> Ref;
    fn AXUIElementCopyElementAtPosition(app: Ref, x: f32, y: f32, element: *mut Ref) -> i32;
    fn AXUIElementSetMessagingTimeout(element: Ref, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(element: Ref, name: Ref, value: *mut Ref) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(
        element: Ref,
        names: Ref,
        options: u32,
        values: *mut Ref,
    ) -> i32;
    fn AXUIElementSetAttributeValue(element: Ref, name: Ref, value: Ref) -> i32;
    fn AXUIElementPerformAction(element: Ref, name: Ref) -> i32;
    fn AXUIElementGetTypeID() -> usize;
    fn AXValueCreate(kind: u32, value: Ref) -> Ref;
    fn AXValueGetValue(value: Ref, kind: u32, to: *mut c_void) -> bool;
    fn AXValueGetTypeID() -> usize;
    /// The number that the window has everywhere else. Apple does not document
    /// it, and all window managers use it.
    fn _AXUIElementGetWindow(element: Ref, number: *mut u32) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRetain(value: Ref) -> Ref;
    fn CFRelease(value: *mut c_void);
    fn CFGetTypeID(value: Ref) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFURLGetTypeID() -> usize;
    fn CFArrayGetTypeID() -> usize;
    fn CFBooleanGetTypeID() -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFBooleanGetValue(value: Ref) -> u8;
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, at: isize) -> Ref;
}

/// Whether the user lets us move windows, press menus and paste. With
/// `ask`, macOS shows them where to allow it.
pub fn is_allowed(ask: bool) -> bool {
    // SAFETY: the key is a constant of the system, and a dictionary of
    // Foundation is one of Core Foundation.
    unsafe {
        let key = &*kAXTrustedCheckOptionPrompt;
        let options = NSDictionary::from_slices(&[key], &[&*NSNumber::new_bool(ask)]);
        AXIsProcessTrustedWithOptions(Retained::as_ptr(&options).cast())
    }
}

/// Ask for the permission, and say how to give it.
pub fn need() -> Result<(), Problem> {
    if is_allowed(true) {
        return Ok(());
    }
    told()
}

/// Say how to give it, without a question of macOS.
pub fn told() -> Result<(), Problem> {
    // The name that the list of macOS has.
    let own = NSRunningApplication::currentApplication().localizedName();
    let own = own.map_or_else(|| "this app".to_string(), |name| name.to_string());
    Err(Problem::new(format!("macOS does not let {own} control other apps yet")).because(format!(
        "Turn {own} on in System Settings, Privacy & Security, Accessibility. \
         If it is on already, remove it from the list and add it again."
    )))
}

/// What is at a place on the screen, such as `AXButton`.
pub fn role_at(x: f64, y: f64) -> Option<String> {
    let mut element = ptr::null();
    // SAFETY: a good answer is a new object that belongs to us, and so is the
    // object that asks.
    let element = unsafe {
        let all = Value(AXUIElementCreateSystemWide());
        AXUIElementSetMessagingTimeout(all.0, PATIENCE);
        let done = AXUIElementCopyElementAtPosition(all.0, x as f32, y as f32, &mut element);
        (done == DONE && !element.is_null()).then(|| Value(element))
    };
    element?.get("AXRole")?.text()
}

/// The panel takes the keyboard and not the front, so this is the app of the
/// user also while they look at the panel.
pub fn front() -> Option<(i32, Option<String>)> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let bundle = app.bundleURL().and_then(|url| url.path()).map(|path| path.to_string());
    Some((app.processIdentifier(), bundle))
}

/// Choose the first entry with one of these names, right below a menu. `None`
/// when the app has none, or it is off now.
pub fn choose(pid: i32, names: &[&str]) -> Option<()> {
    let bar = Value::app(pid)?.get("AXMenuBar")?;
    for menu in bar.get("AXChildren")?.list().iter().skip(1) {
        let inside = menu.get("AXChildren").map(|all| all.list()).unwrap_or_default();
        let entries = inside.iter().filter_map(|menu| menu.get("AXChildren"));
        for entry in entries.flat_map(|all| all.list()) {
            let about = entry.all(&["AXTitle", "AXEnabled"]);
            let title = about.first().and_then(Value::text).unwrap_or_default();
            if names.contains(&title.trim()) && about.get(1).and_then(Value::yes) == Some(true) {
                entry.press("AXPress");
                return Some(());
            }
        }
    }
    None
}

/// Something that an app answered: an element of its interface, a text, a list.
pub struct Value(Ref);

// SAFETY: these objects count their owners in a safe way, and a question about
// an element is a message to another process.
unsafe impl Send for Value {}
// SAFETY: the same.
unsafe impl Sync for Value {}

impl Clone for Value {
    fn clone(&self) -> Self {
        // SAFETY: `self` holds a live object.
        Self(unsafe { CFRetain(self.0) })
    }
}

impl Drop for Value {
    fn drop(&mut self) {
        // SAFETY: each `Value` owns one count.
        unsafe { CFRelease(self.0.cast_mut()) };
    }
}

fn name(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

impl Value {
    /// `None` for a number that no process can have.
    pub fn app(pid: i32) -> Option<Self> {
        if pid <= 0 {
            return None;
        }
        // SAFETY: it makes an object also for a process that is gone.
        unsafe {
            let app = AXUIElementCreateApplication(pid);
            if app.is_null() {
                return None;
            }
            AXUIElementSetMessagingTimeout(app, PATIENCE);
            Some(Self(app))
        }
    }

    fn is(&self, kind: usize) -> bool {
        // SAFETY: `self` holds a live object.
        unsafe { CFGetTypeID(self.0) == kind }
    }

    fn is_element(&self) -> bool {
        // SAFETY: a question without arguments.
        self.is(unsafe { AXUIElementGetTypeID() })
    }

    pub fn get(&self, what: &str) -> Option<Self> {
        if !self.is_element() {
            return None;
        }
        let mut value = ptr::null();
        // SAFETY: a good answer is a new object that belongs to us.
        let done = unsafe {
            AXUIElementCopyAttributeValue(self.0, Retained::as_ptr(&name(what)).cast(), &mut value)
        };
        // Not `then_some`: that makes one in any case, and lets go of nothing.
        (done == DONE && !value.is_null()).then(|| Self(value))
    }

    /// Several at once, which is one message and not many.
    pub fn all(&self, what: &[&str]) -> Vec<Self> {
        if !self.is_element() {
            return Vec::new();
        }
        let names = what.iter().map(|one| name(one)).collect::<Vec<_>>();
        let names = objc2_foundation::NSArray::from_retained_slice(&names);
        let mut values = ptr::null();
        // SAFETY: a good answer is a new list that belongs to us.
        let done = unsafe {
            let names = Retained::as_ptr(&names).cast();
            AXUIElementCopyMultipleAttributeValues(self.0, names, 0, &mut values)
        };
        if done != DONE || values.is_null() {
            return Vec::new();
        }
        Self(values).list()
    }

    pub fn list(&self) -> Vec<Self> {
        // SAFETY: only a list is asked for what is in it, and what comes out
        // gets an owner of its own.
        unsafe {
            if !self.is(CFArrayGetTypeID()) {
                return Vec::new();
            }
            let at = 0..CFArrayGetCount(self.0);
            let one = at.map(|at| CFArrayGetValueAtIndex(self.0, at));
            one.filter(|one| !one.is_null()).map(|one| Self(CFRetain(one))).collect()
        }
    }

    pub fn text(&self) -> Option<String> {
        // SAFETY: a text of Core Foundation is one of Foundation.
        unsafe { self.is(CFStringGetTypeID()).then(|| (*self.0.cast::<NSString>()).to_string()) }
    }

    /// Where a file is, from its address.
    pub fn path(&self) -> Option<String> {
        // SAFETY: an address of Core Foundation is one of Foundation.
        let path = unsafe { self.is(CFURLGetTypeID()).then(|| (*self.0.cast::<NSURL>()).path()) };
        path?.map(|path| path.to_string())
    }

    pub fn yes(&self) -> Option<bool> {
        // SAFETY: only a boolean is asked.
        unsafe { self.is(CFBooleanGetTypeID()).then(|| CFBooleanGetValue(self.0) != 0) }
    }

    pub fn number(&self) -> Option<i64> {
        // SAFETY: a number of Core Foundation is one of Foundation.
        unsafe { self.is(CFNumberGetTypeID()).then(|| (*self.0.cast::<NSNumber>()).as_i64()) }
    }

    fn pair(&self, kind: u32) -> Option<Pair> {
        let mut pair = Pair::default();
        // SAFETY: both kinds are two numbers of 8 bytes, and it says no when
        // the value has another kind.
        let done = unsafe {
            self.is(AXValueGetTypeID()) && AXValueGetValue(self.0, kind, (&raw mut pair).cast())
        };
        done.then_some(pair)
    }

    /// The upper left corner and the size, from the corner of the first screen.
    pub fn frame(&self) -> Option<(Pair, Pair)> {
        Some((self.get("AXPosition")?.pair(POINT)?, self.get("AXSize")?.pair(SIZE)?))
    }

    fn set(&self, what: &str, value: Ref) -> bool {
        let what = name(what);
        // SAFETY: the value is alive during the call.
        unsafe {
            AXUIElementSetAttributeValue(self.0, Retained::as_ptr(&what).cast(), value) == DONE
        }
    }

    fn set_pair(&self, what: &str, kind: u32, pair: Pair) -> bool {
        // SAFETY: both kinds are two numbers of 8 bytes.
        let value = unsafe { AXValueCreate(kind, (&raw const pair).cast()) };
        !value.is_null() && self.set(what, Self(value).0)
    }

    pub fn put(&self, corner: Pair, size: Pair) -> bool {
        // An app keeps a window on its screen, so a size can only fit after
        // the move, and a move only after the size.
        self.set_pair("AXSize", SIZE, size);
        let moved = self.set_pair("AXPosition", POINT, corner);
        self.set_pair("AXSize", SIZE, size) || moved
    }

    pub fn set_yes(&self, what: &str, yes: bool) -> bool {
        self.set(what, Retained::as_ptr(&NSNumber::new_bool(yes)).cast())
    }

    pub fn press(&self, what: &str) -> bool {
        let what = name(what);
        // SAFETY: the element says no when it has no such action.
        unsafe { AXUIElementPerformAction(self.0, Retained::as_ptr(&what).cast()) == DONE }
    }

    /// The number of a window, the same as long as it is open.
    pub fn window(&self) -> Option<u32> {
        let mut number = 0;
        // SAFETY: it only writes the number, and says no for other elements.
        let done =
            self.is_element() && unsafe { _AXUIElementGetWindow(self.0, &mut number) } == DONE;
        (done && number != 0).then_some(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/other-apps.md#2
    /// Nobody has this number, so each question gets no answer.
    #[test]
    fn an_app_that_does_not_answer_is_no_crash() {
        let app = Value::app(i32::MAX).expect("a number that could be one");
        assert!(app.get("AXWindows").is_none());
        assert!(app.get("AXTitle").is_none());
        assert!(app.all(&["AXTitle", "AXRole"]).is_empty());
        assert!(app.list().is_empty() && app.text().is_none() && app.window().is_none());
        assert!(!app.press("AXRaise") && !app.set_yes("AXFrontmost", true));
        assert!(app.frame().is_none());
        assert!(Value::app(0).is_none() && Value::app(-1).is_none());
    }
}
