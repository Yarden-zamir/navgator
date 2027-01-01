//! What the user presses, on any keyboard and before any app or macOS takes it.
//!
//! It only listens: it cannot hold up, change or lose a key. The function that
//! macOS calls hands over and returns. Nothing here keeps or writes down what
//! was pressed, and a [`Heard`] cannot be printed.

// spec: docs/specs/popup.md

use crate::tap::{self, At, Event, Tap, Verdict};
use objc2::rc::Retained;
use objc2_app_kit::NSEvent;
use objc2_core_graphics::{CGEvent, CGEventField, CGEventType};
use objc2_foundation::{NSNumber, NSString};
use std::{
    ffi::{c_char, c_void},
    ptr,
    sync::OnceLock,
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

/// A key for the sound and the like. macOS has no public name for it.
const SPECIAL: CGEventType = CGEventType(14);
const KINDS: &[CGEventType] = &[
    CGEventType::LeftMouseDown,
    CGEventType::RightMouseDown,
    CGEventType::KeyDown,
    CGEventType::FlagsChanged,
    SPECIAL,
    CGEventType::ScrollWheel,
    CGEventType::OtherMouseDown,
];

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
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

/// Tell of everything that the user presses, until the tap goes. `None` when
/// macOS does not allow it.
pub fn listen(tell: impl Fn(Heard) + Send + 'static) -> Option<Tap> {
    Tap::listen(At::Hardware, KINDS, move |heard| {
        if let tap::Heard::Event(event) = heard {
            // What we press for the user is not what they pressed.
            if let Some(what) = what(&event).filter(|_| !event.is_ours()) {
                tell(Heard { what, held: event.held(), from: sender(event.raw()) });
            }
        }
        Verdict::Pass
    })
}

fn what(event: &Event) -> Option<What> {
    let code = || event.number(CGEventField::KeyboardEventKeycode) as u16;
    Some(match event.kind {
        CGEventType::KeyDown => {
            let again = event.number(CGEventField::KeyboardEventAutorepeat) != 0;
            What::Key { code: code(), again }
        }
        CGEventType::FlagsChanged => What::Modifier { code: code() },
        CGEventType::LeftMouseDown => What::Button(1),
        CGEventType::RightMouseDown => What::Button(2),
        CGEventType::OtherMouseDown => {
            let number = event.number(CGEventField::MouseEventButtonNumber);
            What::Button((number + 1).clamp(3, 99) as u8)
        }
        // Most of them come alone, and nobody needs those.
        CGEventType::ScrollWheel if event.held() & HELD != 0 => What::Scroll,
        SPECIAL => {
            let event = NSEvent::eventWithCGEvent(event.raw())?;
            return media(event.subtype().0, event.data1());
        }
        _ => return None,
    })
}

/// A key for the sound and the like is an event of the system with a number in
/// it: the key, whether it is down, and whether the user holds it.
fn media(kind: i16, data: isize) -> Option<What> {
    let is_down = (data >> 8) & 0xff == 0xa;
    let key = u8::try_from((data >> 16) & 0xffff).ok()?;
    (kind == 8 && is_down).then_some(What::Media { key, again: data & 1 != 0 })
}

/// The number of the keyboard. Apple does not document it, so it may be missing.
fn sender(event: &CGEvent) -> u64 {
    type Copy = unsafe extern "C" fn(&CGEvent) -> Ref;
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
