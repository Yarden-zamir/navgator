//! What the user presses, on any keyboard and before any app or macOS takes it.
//!
//! It only listens: it cannot hold up, change or lose a key. The function that
//! macOS calls hands over and returns. Nothing here keeps or writes down what
//! was pressed, and a [`Heard`] cannot be printed.

// spec: docs/specs/popup.md

use crate::tap::{self, At, Event, Tap, Verdict};
use objc2_app_kit::NSEvent;
use objc2_core_graphics::{CGEventField, CGEventType};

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
}

#[derive(Clone, Copy, PartialEq)]
pub enum What {
    /// By its place on the keyboard.
    Key { code: u16 },
    /// A modifier, or Caps Lock, went down or up.
    Modifier { code: u16 },
    /// Sound, light or music, with the number that macOS has for it.
    Media { key: u8 },
    /// The left button is 1, the right one 2, the wheel 3.
    Button(u8),
    /// While a modifier is down.
    Scroll,
}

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
                tell(Heard { what, held: event.held() });
            }
        }
        Verdict::Pass
    })
}

fn what(event: &Event) -> Option<What> {
    let code = || event.number(CGEventField::KeyboardEventKeycode) as u16;
    Some(match event.kind {
        CGEventType::KeyDown => What::Key { code: code() },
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
/// it: the key, and whether it is down.
fn media(kind: i16, data: isize) -> Option<What> {
    let is_down = (data >> 8) & 0xff == 0xa;
    let key = u8::try_from((data >> 16) & 0xffff).ok()?;
    (kind == 8 && is_down).then_some(What::Media { key })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_for_the_sound_counts_once() {
        let down = |key: isize| (key << 16) | 0x0a00;
        assert!(media(8, down(0)) == Some(What::Media { key: 0 }));
        assert!(media(8, down(16) | 1) == Some(What::Media { key: 16 }), "the user holds it");
        assert!(media(8, (16 << 16) | 0x0b00).is_none(), "it goes up");
        assert!(media(7, down(0)).is_none(), "no key");
    }
}
