//! What the user presses, on any keyboard and before any app or macOS takes it.
//!
//! It only listens: it cannot hold up, change or lose a key. The function that
//! macOS calls hands over and returns. Nothing here keeps or writes down what
//! was pressed, and a [`Heard`] cannot be printed.

// spec: docs/specs/popup.md

use crate::strike;
use objc2::rc::Retained;
use objc2_app_kit::NSEvent;
use objc2_core_graphics::CGEvent;
use objc2_foundation::{NSNumber, NSString};
use std::{
    cell::Cell,
    ffi::{c_char, c_void},
    ptr,
    sync::{mpsc, OnceLock},
    thread,
};

/// The name in the config, the number of the key, and its bit while it is down.
pub const MODIFIERS: &[(&str, u16, u64)] = &[
    ("left-ctrl", 59, 0x0001),
    ("left-shift", 56, 0x0002),
    ("right-shift", 60, 0x0004),
    ("left-cmd", 55, 0x0008),
    ("right-cmd", 54, 0x0010),
    ("left-alt", 58, 0x0020),
    ("right-alt", 61, 0x0040),
    ("right-ctrl", 62, 0x2000),
];
/// The key with the globe, and its bit. The arrows and the F keys set it too.
pub const FN: (u16, u64) = (63, 0x0080_0000);
/// The bits of all of these.
pub const HELD: u64 = 0x207f | FN.1;

/// It has no `Debug`, so that no log can have it.
#[derive(Clone, Copy, PartialEq)]
pub struct Heard {
    pub what: What,
    /// The bits of what is down now.
    pub held: u64,
    /// The keyboard, for [`board`]. 0 when macOS does not say it.
    pub from: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    /// By its place on the keyboard. `again` while the user holds it.
    Key { code: u16, again: bool },
    /// A modifier, or Caps Lock, went down or up.
    Modifier { code: u16 },
    /// Sound, light or music, with the number that macOS has for it.
    Media { key: u8, again: bool },
    /// The left button is 1, the right one 2, the wheel 3.
    Button(u8),
    /// While a modifier is down.
    Scroll,
}

type Ref = *mut c_void;
type Call = extern "C" fn(Ref, u32, Ref, Ref) -> Ref;

const LEFT_DOWN: u32 = 1;
const RIGHT_DOWN: u32 = 3;
const KEY_DOWN: u32 = 10;
const FLAGS_CHANGED: u32 = 12;
const SPECIAL: u32 = 14;
const SCROLL: u32 = 22;
const OTHER_DOWN: u32 = 25;
/// macOS turned it off, because it was slow or by itself.
const OFF: [u32; 2] = [0xffff_fffe, 0xffff_ffff];
const BUTTON: u32 = 3;
const AGAIN: u32 = 8;
const CODE: u32 = 9;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(at: u32, place: u32, how: u32, mask: u64, call: Call, info: Ref) -> Ref;
    fn CGEventTapEnable(tap: Ref, on: bool);
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopCommonModes: Ref;
    fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
    fn CFMachPortInvalidate(port: Ref);
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run: Ref, source: Ref, mode: Ref);
    fn CFRunLoopRun();
    fn CFRunLoopStop(run: Ref);
    fn CFRetain(what: *const c_void) -> *const c_void;
    fn CFRelease(what: Ref);
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IORegistryEntryIDMatching(id: u64) -> Ref;
    fn IOServiceGetMatchingService(port: u32, matching: Ref) -> u32;
    fn IORegistryEntrySearchCFProperty(
        entry: u32,
        plane: *const c_char,
        key: Ref,
        allocator: Ref,
        how: u32,
    ) -> *mut objc2::runtime::AnyObject;
    fn IOObjectRelease(object: u32) -> i32;
}

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

/// Someone types a password: macOS keeps the keys from everyone else.
pub fn is_secret() -> bool {
    // SAFETY: it takes nothing and gives a number.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

struct Info {
    tell: Box<dyn Fn(Heard)>,
    tap: Cell<Ref>,
}

/// Listens until it goes.
pub struct Ear {
    tap: usize,
    run: usize,
}

impl Drop for Ear {
    fn drop(&mut self) {
        let (tap, run) = (self.tap as Ref, self.run as Ref);
        // SAFETY: both belong to us until here. Without its port the loop of the
        // thread has nothing left and ends, also when it did not start yet.
        unsafe {
            CGEventTapEnable(tap, false);
            CFMachPortInvalidate(tap);
            CFRunLoopStop(run);
            CFRelease(tap);
            CFRelease(run);
        }
    }
}

/// Tell of everything that the user presses from now on, on a thread of its
/// own. `None` when macOS does not allow it.
pub fn listen(tell: impl Fn(Heard) + Send + 'static) -> Option<Ear> {
    let (send, ear) = mpsc::channel();
    let work = move || {
        const HARDWARE: u32 = 0;
        const LAST: u32 = 1;
        const ONLY_LISTEN: u32 = 1;
        let kinds = [LEFT_DOWN, RIGHT_DOWN, KEY_DOWN, FLAGS_CHANGED, SPECIAL, SCROLL, OTHER_DOWN];
        let mask = kinds.iter().fold(0, |mask, kind| mask | 1_u64 << kind);
        let info = Info { tell: Box::new(tell), tap: Cell::new(ptr::null_mut()) };
        let at = ptr::from_ref(&info).cast_mut().cast();
        // SAFETY: `hear` has the right shape, and `info` lives until the loop of
        // this thread, which alone calls it, came to its end.
        unsafe {
            let tap = CGEventTapCreate(HARDWARE, LAST, ONLY_LISTEN, mask, hear, at);
            if tap.is_null() {
                // The one who asked waits for this.
                let _ = send.send(None);
                return;
            }
            info.tap.set(tap);
            let run = CFRunLoopGetCurrent();
            let source = CFMachPortCreateRunLoopSource(ptr::null_mut(), tap, 0);
            CFRunLoopAddSource(run, source, kCFRunLoopCommonModes);
            CGEventTapEnable(tap, true);
            CFRetain(tap);
            // When nobody waits any more, it goes at once and ends the loop.
            let _ = send.send(Some(Ear { tap: tap as usize, run: CFRetain(run) as usize }));
            CFRunLoopRun();
            CFRelease(source);
            CFRelease(tap);
        }
    };
    let thread = thread::Builder::new().name("hear".to_string());
    thread.spawn(work).ok()?;
    ear.recv().ok()?
}

extern "C" fn hear(_: Ref, kind: u32, event: Ref, info: Ref) -> Ref {
    // SAFETY: `listen` keeps it for as long as this can be called.
    let info = unsafe { &*info.cast::<Info>() };
    if OFF.contains(&kind) {
        // SAFETY: the tap lives as long as `info`.
        unsafe { CGEventTapEnable(info.tap.get(), true) };
        return event;
    }
    // SAFETY: the event is alive during the call.
    let number = |field: u32| unsafe { CGEventGetIntegerValueField(event, field) };
    // What we press for the user is not what they pressed.
    if number(strike::MARK) == strike::OURS {
        return event;
    }
    let again = || number(AGAIN) != 0;
    // SAFETY: as above.
    let held = unsafe { CGEventGetFlags(event) };
    let what = match kind {
        KEY_DOWN => What::Key { code: number(CODE) as u16, again: again() },
        FLAGS_CHANGED => What::Modifier { code: number(CODE) as u16 },
        LEFT_DOWN => What::Button(1),
        RIGHT_DOWN => What::Button(2),
        OTHER_DOWN => What::Button((number(BUTTON) + 1).clamp(3, 99) as u8),
        // Most of them come alone, and nobody needs those.
        SCROLL if held & HELD != 0 => What::Scroll,
        SPECIAL => match special(event) {
            Some(what) => what,
            None => return event,
        },
        _ => return event,
    };
    (info.tell)(Heard { what, held, from: sender(event) });
    event
}

/// A key for the sound and the like is an event of the system with a number in
/// it: the key, whether it is down, and whether the user holds it.
fn special(event: Ref) -> Option<What> {
    // SAFETY: a live event of the kind that this class is for.
    let event = unsafe { event.cast::<CGEvent>().as_ref() }?;
    let event = NSEvent::eventWithCGEvent(event)?;
    media(event.subtype().0, event.data1())
}

fn media(kind: i16, data: isize) -> Option<What> {
    let is_down = (data >> 8) & 0xff == 0xa;
    let key = u8::try_from((data >> 16) & 0xffff).ok()?;
    (kind == 8 && is_down).then_some(What::Media { key, again: data & 1 != 0 })
}

/// The number of the keyboard. Apple does not document it, so it may be missing.
fn sender(event: Ref) -> u64 {
    type Copy = unsafe extern "C" fn(Ref) -> Ref;
    type Sender = unsafe extern "C" fn(Ref) -> u64;
    static CALLS: OnceLock<Option<(Copy, Sender)>> = OnceLock::new();
    let calls = CALLS.get_or_init(|| {
        // SAFETY: these have had this shape since macOS 10.6, and a name that is
        // gone gives null.
        unsafe {
            let find = |name: &std::ffi::CStr| {
                let found = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
                (!found.is_null()).then_some(found)
            };
            let copy = find(c"CGEventCopyIOHIDEvent")?;
            let sender = find(c"IOHIDEventGetSenderID")?;
            Some((
                std::mem::transmute::<Ref, Copy>(copy),
                std::mem::transmute::<Ref, Sender>(sender),
            ))
        }
    });
    let Some((copy, sender)) = calls else { return 0 };
    // SAFETY: the event is alive, and a copy belongs to us.
    unsafe {
        let hardware = copy(event);
        if hardware.is_null() {
            return 0;
        }
        let from = sender(hardware);
        CFRelease(hardware);
        from
    }
}

/// A keyboard, as it calls itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub name: String,
    pub built_in: bool,
}

/// The keyboard with this number, if it is still there.
pub fn board(from: u64) -> Option<Board> {
    if from == 0 {
        return None;
    }
    // SAFETY: the dictionary goes to the search, which lets go of it. The entry
    // is released once, and each property belongs to us.
    unsafe {
        let entry = IOServiceGetMatchingService(0, IORegistryEntryIDMatching(from));
        if entry == 0 {
            return None;
        }
        // In the entry, else in what it hangs on.
        const UP: u32 = 3;
        let get = |key: &str| {
            let key = NSString::from_str(key);
            let key = Retained::as_ptr(&key).cast_mut().cast();
            let plane = c"IOService".as_ptr();
            let found = IORegistryEntrySearchCFProperty(entry, plane, key, ptr::null_mut(), UP);
            Retained::from_raw(found)
        };
        let name = get("Product");
        let name = name.as_deref().and_then(|name| name.downcast_ref::<NSString>());
        let built_in = get("Built-In");
        let built_in = built_in.as_deref().and_then(|yes| yes.downcast_ref::<NSNumber>());
        let board = Board {
            name: name.map(ToString::to_string).unwrap_or_default(),
            built_in: built_in.is_some_and(NSNumber::as_bool),
        };
        IOObjectRelease(entry);
        Some(board)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_for_the_sound_counts_once() {
        let down = |key: isize, again: isize| (key << 16) | 0x0a00 | again;
        assert!(media(8, down(0, 0)) == Some(What::Media { key: 0, again: false }));
        assert!(media(8, down(16, 1)) == Some(What::Media { key: 16, again: true }));
        assert!(media(8, (16 << 16) | 0x0b00).is_none(), "it goes up");
        assert!(media(7, down(0, 0)).is_none(), "no key");
    }

    #[test]
    fn a_keyboard_that_is_gone_has_no_name() {
        assert_eq!(board(0), None);
        assert_eq!(board(1), None);
    }
}
