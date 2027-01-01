//! The part of the accessibility interface of macOS that we use, in a
//! safe shape: the windows and the menus of other apps.
//!
//! Every question goes to the other app and waits for it, so an app that hangs
//! gets little time. Without the permission of the user all answers are empty.

// spec: docs/specs/other-apps.md

use navgator_core::problem::Problem;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFGetTypeID, CFNumber, CFRetained, CFString, CFType, CFURL,
};
use std::ptr::NonNull;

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

/// What a question gives: an object that belongs to us, or nothing.
type Given = Option<NonNull<CFType>>;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    static kAXTrustedCheckOptionPrompt: &'static CFString;
    fn AXIsProcessTrustedWithOptions(options: &CFDictionary) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> Given;
    fn AXUIElementCreateSystemWide() -> Given;
    fn AXUIElementCopyElementAtPosition(app: &CFType, x: f32, y: f32, element: &mut Given) -> i32;
    fn AXUIElementSetMessagingTimeout(element: &CFType, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(element: &CFType, name: &CFString, value: &mut Given) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(
        element: &CFType,
        names: &CFArray,
        options: u32,
        values: &mut Given,
    ) -> i32;
    fn AXUIElementSetAttributeValue(element: &CFType, name: &CFString, value: &CFType) -> i32;
    fn AXUIElementPerformAction(element: &CFType, name: &CFString) -> i32;
    fn AXUIElementGetTypeID() -> usize;
    fn AXValueCreate(kind: u32, value: &Pair) -> Given;
    fn AXValueGetValue(value: &CFType, kind: u32, to: &mut Pair) -> bool;
    fn AXValueGetTypeID() -> usize;
    /// The number that the window has everywhere else. Apple does not document
    /// it, and all window managers use it.
    fn _AXUIElementGetWindow(element: &CFType, number: &mut u32) -> i32;
}

/// Whether the user lets us move windows, press menus and paste. With
/// `ask`, macOS shows them where to allow it.
pub fn is_allowed(ask: bool) -> bool {
    // SAFETY: the key is a constant of the system.
    unsafe {
        let (key, ask) = (kAXTrustedCheckOptionPrompt, CFBoolean::new(ask));
        AXIsProcessTrustedWithOptions(CFDictionary::from_slices(&[key], &[ask]).as_opaque())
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
    // SAFETY: a good answer is a new object that belongs to us, and so is the
    // object that asks.
    let element = unsafe {
        let all = Value::given(AXUIElementCreateSystemWide())?;
        AXUIElementSetMessagingTimeout(&all.0, PATIENCE);
        Value::answer(|to| AXUIElementCopyElementAtPosition(&all.0, x as f32, y as f32, to))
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
#[derive(Clone)]
pub struct Value(CFRetained<CFType>);

// SAFETY: these objects count their owners in a safe way, and a question about
// an element is a message to another process.
unsafe impl Send for Value {}
// SAFETY: the same.
unsafe impl Sync for Value {}

impl Value {
    /// # Safety
    /// The object is new, and nobody else lets go of it.
    unsafe fn given(new: Given) -> Option<Self> {
        new.map(|new| Self(CFRetained::from_raw(new)))
    }

    /// # Safety
    /// `ask` gives a new object when it says that it is done.
    unsafe fn answer(ask: impl FnOnce(&mut Given) -> i32) -> Option<Self> {
        let mut value = None;
        let done = ask(&mut value) == DONE;
        Self::given(value.filter(|_| done))
    }

    /// `None` for a number that no process can have.
    pub fn app(pid: i32) -> Option<Self> {
        if pid <= 0 {
            return None;
        }
        // SAFETY: it makes an object also for a process that is gone.
        let app = unsafe { Self::given(AXUIElementCreateApplication(pid)) }?;
        // SAFETY: a message to a live object.
        unsafe { AXUIElementSetMessagingTimeout(&app.0, PATIENCE) };
        Some(app)
    }

    fn is(&self, kind: unsafe extern "C" fn() -> usize) -> bool {
        // SAFETY: a question without arguments.
        CFGetTypeID(Some(&self.0)) == unsafe { kind() }
    }

    fn element(&self) -> Option<&CFType> {
        self.is(AXUIElementGetTypeID).then_some(&self.0)
    }

    pub fn get(&self, what: &str) -> Option<Self> {
        let (element, name) = (self.element()?, CFString::from_str(what));
        // SAFETY: a good answer is a new object that belongs to us.
        unsafe { Self::answer(|to| AXUIElementCopyAttributeValue(element, &name, to)) }
    }

    /// Several at once, which is one message and not many.
    pub fn all(&self, what: &[&str]) -> Vec<Self> {
        let names = what.iter().map(|one| CFString::from_str(one)).collect::<Vec<_>>();
        let names = CFArray::from_retained_objects(&names);
        // SAFETY: a good answer is a new list that belongs to us.
        let ask = |element: &CFType| unsafe {
            let names = names.as_opaque();
            Self::answer(|to| AXUIElementCopyMultipleAttributeValues(element, names, 0, to))
        };
        self.element().and_then(ask).map(|all| all.list()).unwrap_or_default()
    }

    pub fn list(&self) -> Vec<Self> {
        let Some(all) = self.0.downcast_ref::<CFArray>() else { return Vec::new() };
        // SAFETY: what is in the list of an app is an object.
        unsafe { all.cast_unchecked::<CFType>() }.iter().map(Self).collect()
    }

    pub fn text(&self) -> Option<String> {
        self.0.downcast_ref::<CFString>().map(ToString::to_string)
    }

    /// Where a file is, from its address.
    pub fn path(&self) -> Option<String> {
        self.0.downcast_ref::<CFURL>()?.to_file_path()?.into_os_string().into_string().ok()
    }

    pub fn yes(&self) -> Option<bool> {
        self.0.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)
    }

    pub fn number(&self) -> Option<i64> {
        self.0.downcast_ref::<CFNumber>()?.as_i64()
    }

    fn pair(&self, kind: u32) -> Option<Pair> {
        let mut pair = Pair::default();
        // SAFETY: both kinds are two numbers of 8 bytes, and it says no when
        // the value has another kind.
        let done =
            self.is(AXValueGetTypeID) && unsafe { AXValueGetValue(&self.0, kind, &mut pair) };
        done.then_some(pair)
    }

    /// The upper left corner and the size, from the corner of the first screen.
    pub fn frame(&self) -> Option<(Pair, Pair)> {
        Some((self.get("AXPosition")?.pair(POINT)?, self.get("AXSize")?.pair(SIZE)?))
    }

    fn set(&self, what: &str, value: &CFType) -> bool {
        let what = CFString::from_str(what);
        // SAFETY: the value is alive during the call.
        unsafe { AXUIElementSetAttributeValue(&self.0, &what, value) == DONE }
    }

    fn set_pair(&self, what: &str, kind: u32, pair: Pair) -> bool {
        // SAFETY: both kinds are two numbers of 8 bytes, and the value is new.
        let value = unsafe { Self::given(AXValueCreate(kind, &pair)) };
        value.is_some_and(|value| self.set(what, &value.0))
    }

    pub fn put(&self, corner: Pair, size: Pair) -> bool {
        // An app keeps a window on its screen, so a size can only fit after
        // the move, and a move only after the size.
        self.set_pair("AXSize", SIZE, size);
        let moved = self.set_pair("AXPosition", POINT, corner);
        self.set_pair("AXSize", SIZE, size) || moved
    }

    pub fn set_yes(&self, what: &str, yes: bool) -> bool {
        self.set(what, CFBoolean::new(yes))
    }

    pub fn press(&self, what: &str) -> bool {
        // SAFETY: the element says no when it has no such action.
        unsafe { AXUIElementPerformAction(&self.0, &CFString::from_str(what)) == DONE }
    }

    /// The number of a window, the same as long as it is open.
    pub fn window(&self) -> Option<u32> {
        let mut number = 0;
        // SAFETY: it only writes the number, and says no for other elements.
        let done = unsafe { _AXUIElementGetWindow(self.element()?, &mut number) } == DONE;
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
