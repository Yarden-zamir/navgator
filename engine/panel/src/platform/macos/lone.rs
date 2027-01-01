//! One modifier that is pressed and let go alone, such as the left Command.
//!
//! macOS has no shortcut like that, so this listens to the keyboard. It only
//! listens: it cannot hold up, change or lose a key, and it keeps no key that
//! it hears.
//!
//! It does not hear everything: the Dock takes Cmd+Tab first, and other apps
//! take their shortcuts. macOS still counts those presses, and a count that
//! grew while the modifier was down says that it was no tap.

// spec: docs/specs/shortcuts.md

use navgator_core::sync::Held;
use navgator_mac::{
    hear::{HELD, MODIFIERS},
    tap::{At, Heard, Tap, Verdict},
};
use objc2_core_graphics::{CGEventField, CGEventSource, CGEventSourceStateID, CGEventType};
use std::{
    collections::BTreeSet,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

/// Longer is not a tap: the user thought about a shortcut.
const LONGEST: Duration = Duration::from_millis(400);
/// What makes a shortcut of a modifier that is down.
const PRESSES: [CGEventType; 5] = [
    CGEventType::LeftMouseDown,
    CGEventType::RightMouseDown,
    CGEventType::KeyDown,
    CGEventType::ScrollWheel,
    CGEventType::OtherMouseDown,
];
pub fn code(name: &str) -> Option<u16> {
    MODIFIERS.iter().find(|key| key.0 == name).map(|key| key.1)
}

/// How often each of `PRESSES` happened, also those that nobody lets us hear.
type Count = [u32; PRESSES.len()];

/// Finds a tap in what the keyboard says.
#[derive(Debug, Default)]
struct Taps {
    /// The key that is down alone, since when, and the count at that time.
    down: Option<(u16, Instant, Count)>,
}

impl Taps {
    /// A modifier went down or up. The answer is the key that was tapped.
    fn change(&mut self, code: u16, held: u64, now: Instant, count: Count) -> Option<u16> {
        let held = held & HELD;
        let own = MODIFIERS.iter().find(|key| key.1 == code).map(|key| key.2);
        let before = self.down.take();
        match own {
            Some(own) if held == own && before.is_none() => {
                self.down = Some((code, now, count));
                None
            }
            _ => before
                .filter(|(down, ..)| *down == code && held == 0)
                .filter(|(_, since, then)| now - *since <= LONGEST && *then == count)
                .map(|(down, ..)| down),
        }
    }

    /// Another key or the mouse: it is a shortcut, and no tap.
    fn other(&mut self) {
        self.down = None;
    }
}

type Tell = Box<dyn Fn(u16) + Send + Sync>;

struct Ears {
    taps: Mutex<Taps>,
    wanted: Mutex<BTreeSet<u16>>,
    tell: Tell,
}

static EARS: OnceLock<Ears> = OnceLock::new();

/// What the hardware counted. The count of the session lacks what was taken.
fn count() -> Count {
    PRESSES.map(|kind| {
        CGEventSource::counter_for_event_type(CGEventSourceStateID::HIDSystemState, kind)
    })
}

fn hear(heard: Heard) -> Verdict {
    let Some(ears) = EARS.get() else { return Verdict::Pass };
    let tapped = match heard {
        Heard::Event(event) if event.kind == CGEventType::FlagsChanged => {
            let code = event.number(CGEventField::KeyboardEventKeycode) as u16;
            ears.taps.held().change(code, event.held(), Instant::now(), count())
        }
        _ => {
            ears.taps.held().other();
            None
        }
    };
    if let Some(code) = tapped.filter(|code| ears.wanted.held().contains(code)) {
        (ears.tell)(code);
    }
    Verdict::Pass
}

/// Get ready to call `tell`. Nothing listens before someone wants a key.
pub fn on_tap(tell: impl Fn(u16) + Send + Sync + 'static) {
    let ears = Ears { taps: Mutex::default(), wanted: Mutex::default(), tell: Box::new(tell) };
    // The app calls it once.
    let _ = EARS.set(ears);
}

/// Listen for these keys from now on, in place of those before.
pub fn want(codes: BTreeSet<u16>) {
    static LISTENS: OnceLock<()> = OnceLock::new();
    static TAP: OnceLock<Tap> = OnceLock::new();
    let Some(ears) = EARS.get() else { return };
    let some = !codes.is_empty();
    *ears.wanted.held() = codes;
    if some && LISTENS.set(()).is_ok() {
        let kinds = [&PRESSES[..], &[CGEventType::FlagsChanged]].concat();
        Tap::listen_once_allowed(At::Last, kinds, hear, |tap| {
            // It stays until the app ends.
            let _ = TAP.set(tap);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEFT: (u16, u64) = (55, 0x8);
    const RIGHT: (u16, u64) = (54, 0x10);
    const SHIFT: (u16, u64) = (56, 0x2);

    /// What came of these: a modifier with all that is down after it, or
    /// `None` for any other key. Each comes `step` after the one before.
    fn tapped(events: &[Option<(u16, u64)>], step: u64) -> Vec<u16> {
        let (mut taps, mut now) = (Taps::default(), Instant::now());
        let one = |event: &Option<(u16, u64)>| {
            now += Duration::from_millis(step);
            match event {
                Some((code, held)) => taps.change(*code, *held, now, Count::default()),
                None => {
                    taps.other();
                    None
                }
            }
        };
        events.iter().filter_map(one).collect()
    }

    // spec: docs/specs/shortcuts.md#6
    #[test]
    fn a_modifier_alone_is_a_tap() {
        assert_eq!(tapped(&[Some(LEFT), Some((55, 0))], 50), [55]);
        assert_eq!(tapped(&[Some(RIGHT), Some((54, 0))], 50), [54]);
        // Caps Lock is on, which has a bit of its own.
        assert_eq!(tapped(&[Some((55, 0x1_0008)), Some((55, 0x1_0000))], 50), [55]);
        let twice = [Some(LEFT), Some((55, 0)), Some(LEFT), Some((55, 0))];
        assert_eq!(tapped(&twice, 50), [55, 55]);
    }

    // spec: docs/specs/shortcuts.md#6
    #[test]
    fn a_shortcut_is_no_tap() {
        assert!(tapped(&[Some(LEFT), None, Some((55, 0))], 50).is_empty(), "cmd+c, cmd+click");
        assert!(tapped(&[Some(LEFT), Some((55, 0))], 500).is_empty(), "held for long");
        let with_shift = [Some(LEFT), Some((56, 0xa)), Some((56, 0x8)), Some((55, 0))];
        assert!(tapped(&with_shift, 50).is_empty());
        let after_shift = [Some(SHIFT), Some((55, 0xa)), Some((55, 0x2)), Some((56, 0))];
        assert!(tapped(&after_shift, 50).is_empty());
        let both = [Some(LEFT), Some((54, 0x18)), Some((55, 0x10)), Some((54, 0))];
        assert!(tapped(&both, 50).is_empty());
        let fn_first = [Some((63, 0x80_0000)), Some((55, 0x80_0008)), Some((55, 0x80_0000))];
        assert!(tapped(&fn_first, 50).is_empty());
    }

    /// Cmd goes down and up 50 ms later, with these counts.
    fn tap(taps: &mut Taps, now: &mut Instant, down: Count, up: Count) -> Option<u16> {
        *now += Duration::from_millis(50);
        assert_eq!(taps.change(LEFT.0, LEFT.1, *now, down), None);
        *now += Duration::from_millis(50);
        taps.change(LEFT.0, 0, *now, up)
    }

    // spec: docs/specs/shortcuts.md#16
    #[test]
    fn a_press_that_nobody_lets_us_hear_is_no_tap() {
        let before: Count = [7, 1, u32::MAX, 90, 3];
        for hidden in 0..PRESSES.len() {
            let (mut taps, mut now) = (Taps::default(), Instant::now());
            let mut after = before;
            // The count starts again at zero after the highest number.
            after[hidden] = after[hidden].wrapping_add(1);
            assert_eq!(tap(&mut taps, &mut now, before, after), None, "{:?}", PRESSES[hidden]);
            // The next one is clean, and so is the one right after it.
            assert_eq!(tap(&mut taps, &mut now, after, after), Some(55));
            assert_eq!(tap(&mut taps, &mut now, after, after), Some(55));
        }
    }

    // spec: docs/specs/shortcuts.md#16
    #[test]
    fn a_press_between_two_taps_spoils_none() {
        let (mut taps, mut now) = (Taps::default(), Instant::now());
        let (first, second) = ([0, 0, 1, 0, 0], [0, 0, 2, 0, 0]);
        assert_eq!(tap(&mut taps, &mut now, first, first), Some(55));
        assert_eq!(tap(&mut taps, &mut now, second, second), Some(55));
    }
}
