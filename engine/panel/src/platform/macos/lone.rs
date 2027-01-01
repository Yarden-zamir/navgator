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
    use crate::dice::cases;

    // spec: docs/specs/shortcuts.md#6,16
    #[test]
    fn a_tap_is_one_modifier_that_comes_and_goes_alone() {
        let (down, up) = ((55, 0x8), (55, 0));
        for (events, step, taps) in [
            (&[down, up, down, up][..], 50, &[55, 55][..]),
            (&[(54, 0x10), (54, 0)], 50, &[54]),
            // Caps Lock is on, which has a bit of its own.
            (&[(55, 0x1_0008), (55, 0x1_0000)], 50, &[55]),
            (&[down, up], 400, &[55]),
            (&[down, up], 401, &[]),
            // Any other key, such as in cmd+c.
            (&[down, (0, 0), up], 50, &[]),
            // With Shift, before and after, the other Command and fn.
            (&[down, (56, 0xa), (56, 0x8), up], 50, &[]),
            (&[(56, 0x2), (55, 0xa), (55, 0x2), (56, 0)], 50, &[]),
            (&[down, (54, 0x18), (55, 0x10), (54, 0)], 50, &[]),
            (&[(63, 0x80_0000), (55, 0x80_0008), (55, 0x80_0000)], 50, &[]),
        ] {
            let (mut all, mut now) = (Taps::default(), Instant::now());
            let found = events.iter().filter_map(|(code, held)| {
                now += Duration::from_millis(step);
                if *code == 0 {
                    all.other();
                    return None;
                }
                all.change(*code, *held, now, Count::default())
            });
            assert_eq!(found.collect::<Vec<_>>(), taps, "{events:?}");
        }
        // What nobody lets us hear is counted. The count starts again at zero
        // after the highest number.
        cases(200, |dice| {
            let (mut taps, now) = (Taps::default(), Instant::now());
            let mut count = [u32::MAX; PRESSES.len()];
            for _ in 0..5 {
                let mut press = || {
                    let hidden = dice.coin();
                    let at = dice.roll(PRESSES.len());
                    count[at] = count[at].wrapping_add(u32::from(hidden));
                    (hidden, count)
                };
                let ((_, before), (hidden, after)) = (press(), press());
                assert_eq!(taps.change(55, 0x8, now, before), None);
                assert_eq!(taps.change(55, 0, now, after), (!hidden).then_some(55));
            }
        });
    }
}
