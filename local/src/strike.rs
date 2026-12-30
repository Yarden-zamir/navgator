//! Presses keys and mouse buttons for the user, as if they did it.
//!
//! It needs the Accessibility permission. Ask for it before.

use navgator_core::{command::Chord, problem::Problem};
use objc2::rc::Retained;
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_foundation::NSPoint;
use std::{ffi::c_void, ptr, thread, time::Duration};

type Ref = *mut c_void;

/// Marks what comes from here, so that navgator does not take it for the user.
pub const OURS: i64 = 0x6e61_7667;
/// The field for such a mark, and that of the count of clicks.
pub const MARK: u32 = 42;
const CLICKS: u32 = 1;
const HID: u32 = 0;
/// Between down and up. Some apps miss a shorter one.
const HELD: Duration = Duration::from_millis(12);

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventCreate(source: Ref) -> Ref;
    fn CGEventGetLocation(event: Ref) -> Point;
    fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, at: Point, button: u32) -> Ref;
    fn CGEventSetFlags(event: Ref, flags: u64);
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
    fn CGEventPost(tap: u32, event: Ref);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(what: Ref);
}

/// The place of each key on a keyboard of the US, as macOS counts them.
const KEYS: &[(&str, u16)] = &[
    ("a", 0),
    ("s", 1),
    ("d", 2),
    ("f", 3),
    ("h", 4),
    ("g", 5),
    ("z", 6),
    ("x", 7),
    ("c", 8),
    ("v", 9),
    ("b", 11),
    ("q", 12),
    ("w", 13),
    ("e", 14),
    ("r", 15),
    ("y", 16),
    ("t", 17),
    ("1", 18),
    ("2", 19),
    ("3", 20),
    ("4", 21),
    ("6", 22),
    ("5", 23),
    ("=", 24),
    ("9", 25),
    ("7", 26),
    ("-", 27),
    ("8", 28),
    ("0", 29),
    ("]", 30),
    ("o", 31),
    ("u", 32),
    ("[", 33),
    ("i", 34),
    ("p", 35),
    ("enter", 36),
    ("l", 37),
    ("j", 38),
    ("'", 39),
    ("k", 40),
    (";", 41),
    ("\\", 42),
    (",", 43),
    ("/", 44),
    ("n", 45),
    ("m", 46),
    (".", 47),
    ("tab", 48),
    ("space", 49),
    ("`", 50),
    ("backspace", 51),
    ("escape", 53),
    ("f17", 64),
    ("f18", 79),
    ("f19", 80),
    ("f20", 90),
    ("f5", 96),
    ("f6", 97),
    ("f7", 98),
    ("f3", 99),
    ("f8", 100),
    ("f9", 101),
    ("f11", 103),
    ("f13", 105),
    ("f16", 106),
    ("f14", 107),
    ("f10", 109),
    ("f12", 111),
    ("f15", 113),
    ("home", 115),
    ("pageup", 116),
    ("delete", 117),
    ("f4", 118),
    ("end", 119),
    ("f2", 120),
    ("pagedown", 121),
    ("f1", 122),
    ("left", 123),
    ("right", 124),
    ("down", 125),
    ("up", 126),
];

fn code(key: &str) -> Option<u16> {
    KEYS.iter().find(|known| known.0 == key).map(|known| known.1)
}

fn flags(chord: &Chord) -> u64 {
    let mods = chord.mods;
    let bits = [(mods.shift, 17), (mods.ctrl, 18), (mods.alt, 19), (mods.cmd, 20)];
    bits.iter().filter(|(held, _)| *held).fold(0, |flags, (_, bit)| flags | 1 << bit)
}

/// Send it and let go of it.
fn post(event: Ref) {
    if event.is_null() {
        return;
    }
    // SAFETY: a live event that belongs to us, and nobody has it after this.
    unsafe {
        CGEventSetIntegerValueField(event, MARK, OURS);
        CGEventPost(HID, event);
        CFRelease(event);
    }
}

/// Press a key with its modifiers in the app that has the keyboard.
pub fn press(chord: &Chord) -> Result<(), Problem> {
    let code = code(&chord.key).ok_or_else(|| {
        Problem::new(format!("Cannot press {}", chord.signs()))
            .because(format!("{:?} is no key that navgator can press", chord.key))
    })?;
    for down in [true, false] {
        // SAFETY: no source is allowed, and `post` lets go of the event.
        unsafe {
            let event = CGEventCreateKeyboardEvent(ptr::null_mut(), code, down);
            if !event.is_null() {
                // Without it, a modifier that the user still holds would count.
                CGEventSetFlags(event, flags(chord));
            }
            post(event);
        }
        thread::sleep(HELD);
    }
    Ok(())
}

/// Where the pointer is.
pub fn pointer() -> Point {
    // SAFETY: a new event knows the place, and it is released once.
    unsafe {
        let event = CGEventCreate(ptr::null_mut());
        if event.is_null() {
            return Point::default();
        }
        let at = CGEventGetLocation(event);
        CFRelease(event);
        at
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Right,
    Middle,
    /// On the side of a mouse.
    Back,
    Forward,
}

/// Click where the pointer is.
pub fn click(button: Button) {
    const RIGHT: [u32; 2] = [3, 4];
    const OTHER: [u32; 2] = [25, 26];
    let (kinds, number) = match button {
        Button::Right => (RIGHT, 1),
        Button::Middle => (OTHER, 2),
        Button::Back => (OTHER, 3),
        Button::Forward => (OTHER, 4),
    };
    let at = pointer();
    for kind in kinds {
        // SAFETY: no source is allowed, and `post` lets go of the event.
        unsafe {
            let event = CGEventCreateMouseEvent(ptr::null_mut(), kind, at, number);
            if !event.is_null() {
                CGEventSetFlags(event, 0);
                CGEventSetIntegerValueField(event, CLICKS, 1);
            }
            post(event);
        }
        thread::sleep(HELD);
    }
}

/// The keys above the numbers that belong to the sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    Play = 16,
    Next = 17,
    Previous = 18,
}

pub fn media(key: Media) {
    /// Such a key is an event of the system with this number.
    const SPECIAL: i16 = 8;
    for state in [0xa, 0xb] {
        let data = ((key as isize) << 16) | (state << 8);
        let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::SystemDefined,
            NSPoint::new(0., 0.),
            NSEventModifierFlags(state as usize * 0x100),
            0.,
            0,
            None,
            SPECIAL,
            data,
            -1,
        );
        let Some(event) = event.as_ref().and_then(|event| event.CGEvent()) else { return };
        // SAFETY: the event lives until the end of this turn.
        unsafe { CGEventPost(HID, Retained::as_ptr(&event).cast_mut().cast()) };
        thread::sleep(HELD);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn a_key_has_one_place_and_a_place_one_key() {
        let names = KEYS.iter().map(|key| key.0).collect::<HashSet<_>>();
        let codes = KEYS.iter().map(|key| key.1).collect::<HashSet<_>>();
        assert_eq!((names.len(), codes.len()), (KEYS.len(), KEYS.len()));
        for letter in ('a'..='z').chain('0'..='9') {
            assert!(code(&letter.to_string()).is_some(), "{letter}");
        }
        assert!((1..=20).all(|number| code(&format!("f{number}")).is_some()));
        assert!(press(&"cmd+moon".parse().unwrap()).is_err());
    }

    #[test]
    fn modifiers_have_the_bits_of_macos() {
        let of = |text: &str| flags(&text.parse().unwrap());
        assert_eq!(of("cmd+["), 0x10_0000);
        assert_eq!(of("ctrl+alt+shift+cmd+a"), 0x1e_0000);
        assert_eq!(of("a"), 0);
    }
}
