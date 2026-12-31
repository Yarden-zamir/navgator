//! Presses keys and mouse buttons for the user, as if they did it.
//!
//! It needs the Accessibility permission. Ask for it before.

use navgator_core::{command::Chord, problem::Problem};
use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton,
};
use objc2_foundation::NSPoint;
use std::{thread, time::Duration};

/// Between down and up. Some apps miss a shorter one.
const HELD: Duration = Duration::from_millis(12);

/// An event that we make for the user. Each one has our mark, so that nobody
/// here takes it for theirs.
pub struct Stroke(CFRetained<CGEvent>);

impl Stroke {
    const OURS: i64 = 0x6e61_7667;

    fn of(event: impl Into<CFRetained<CGEvent>>) -> Self {
        let event = event.into();
        CGEvent::set_integer_value_field(
            Some(&event),
            CGEventField::EventSourceUserData,
            Self::OURS,
        );
        Self(event)
    }

    /// Whether it is one of these.
    pub(crate) fn is(event: &CGEvent) -> bool {
        CGEvent::integer_value_field(Some(event), CGEventField::EventSourceUserData) == Self::OURS
    }

    fn key(code: u16, down: bool, flags: CGEventFlags) -> Option<Self> {
        let event = CGEvent::new_keyboard_event(None, code, down)?;
        // Without it, a modifier that the user still holds would count.
        CGEvent::set_flags(Some(&event), flags);
        Some(Self::of(event))
    }

    pub fn mouse(kind: CGEventType, at: NSPoint, button: u32) -> Option<Self> {
        CGEvent::new_mouse_event(None, kind, at, CGMouseButton(button)).map(Self::of)
    }

    pub(crate) fn event(&self) -> &CGEvent {
        &self.0
    }

    /// Send it as if it came from a keyboard or a mouse.
    fn post(&self) {
        CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&self.0));
    }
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

fn flags(chord: &Chord) -> CGEventFlags {
    let mods = chord.mods;
    let all = [
        (mods.shift, CGEventFlags::MaskShift),
        (mods.ctrl, CGEventFlags::MaskControl),
        (mods.alt, CGEventFlags::MaskAlternate),
        (mods.cmd, CGEventFlags::MaskCommand),
    ];
    CGEventFlags(all.iter().filter(|(held, _)| *held).fold(0, |bits, (_, flag)| bits | flag.0))
}

/// Press a key with its modifiers in the app that has the keyboard.
pub fn press(chord: &Chord) -> Result<(), Problem> {
    let code = code(&chord.key).ok_or_else(|| {
        Problem::new(format!("Cannot press {}", chord.signs()))
            .because(format!("{:?} is no key that can be pressed", chord.key))
    })?;
    for down in [true, false] {
        if let Some(stroke) = Stroke::key(code, down, flags(chord)) {
            stroke.post();
        }
        thread::sleep(HELD);
    }
    Ok(())
}

/// Where the pointer is. A new event knows it.
pub fn pointer() -> NSPoint {
    CGEvent::new(None).map_or(NSPoint::ZERO, |event| CGEvent::location(Some(&event)))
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
    const RIGHT: [CGEventType; 2] = [CGEventType::RightMouseDown, CGEventType::RightMouseUp];
    const OTHER: [CGEventType; 2] = [CGEventType::OtherMouseDown, CGEventType::OtherMouseUp];
    let (kinds, number) = match button {
        Button::Right => (RIGHT, 1),
        Button::Middle => (OTHER, 2),
        Button::Back => (OTHER, 3),
        Button::Forward => (OTHER, 4),
    };
    let at = pointer();
    for kind in kinds {
        if let Some(stroke) = Stroke::mouse(kind, at, number) {
            let event = Some(stroke.event());
            CGEvent::set_flags(event, CGEventFlags(0));
            CGEvent::set_integer_value_field(event, CGEventField::MouseEventClickState, 1);
            stroke.post();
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

impl Stroke {
    fn media(key: Media, down: bool) -> Option<Self> {
        /// Such a key is an event of the system with this number.
        const SPECIAL: i16 = 8;
        let state = if down { 0xa } else { 0xb };
        let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::SystemDefined,
            NSPoint::ZERO,
            NSEventModifierFlags(state << 8),
            0.,
            0,
            None,
            SPECIAL,
            ((key as isize) << 16) | ((state as isize) << 8),
            -1,
        );
        event?.CGEvent().map(Self::of)
    }
}

pub fn media(key: Media) {
    for down in [true, false] {
        let Some(stroke) = Stroke::media(key, down) else { return };
        stroke.post();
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
        let of = |text: &str| flags(&text.parse().unwrap()).0;
        assert_eq!(of("cmd+["), 0x10_0000);
        assert_eq!(of("ctrl+alt+shift+cmd+a"), 0x1e_0000);
        assert_eq!(of("a"), 0);
    }
    // spec: docs/specs/keys-on-screen.md#9
    /// It only makes them, and sends none.
    #[test]
    fn what_we_press_has_our_mark() {
        let paste = flags(&"cmd+v".parse().unwrap());
        let strokes = [
            Stroke::key(9, true, paste),
            Stroke::mouse(CGEventType::LeftMouseUp, NSPoint::ZERO, 0),
            Stroke::media(Media::Play, true),
        ];
        for stroke in strokes {
            assert!(Stroke::is(stroke.expect("an event").event()));
        }
        assert!(!Stroke::is(&CGEvent::new(None).expect("an event")), "one of the user");
    }
}
