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

use navgator_mac::access;
use std::{
    collections::BTreeSet,
    ffi::c_void,
    ptr,
    sync::{Mutex, OnceLock, PoisonError},
    thread,
    time::{Duration, Instant},
};

/// Longer is not a tap: the user thought about a shortcut.
const LONGEST: Duration = Duration::from_millis(400);
/// Until the user allows it.
const LATER: Duration = Duration::from_secs(2);

/// The name in the config, the number of the key, and its bit while it is down.
const KEYS: &[(&str, u16, u64)] = &[
    ("left-ctrl", 59, 0x0001),
    ("left-shift", 56, 0x0002),
    ("right-shift", 60, 0x0004),
    ("left-cmd", 55, 0x0008),
    ("right-cmd", 54, 0x0010),
    ("left-alt", 58, 0x0020),
    ("right-alt", 61, 0x0040),
    ("right-ctrl", 62, 0x2000),
];
/// All bits above, and the one of the key with the globe.
const HELD: u64 = 0x207f | 0x0080_0000;

pub fn code(name: &str) -> Option<u16> {
    KEYS.iter().find(|key| key.0 == name).map(|key| key.1)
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
        let own = KEYS.iter().find(|key| key.1 == code).map(|key| key.2);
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

type Heard = Box<dyn Fn(u16) + Send + Sync>;

struct Ears {
    taps: Mutex<Taps>,
    wanted: Mutex<BTreeSet<u16>>,
    heard: Heard,
}

static EARS: OnceLock<Ears> = OnceLock::new();
static TAP: Mutex<usize> = Mutex::new(0);

fn held<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Ref = *mut c_void;
type Call = extern "C" fn(Ref, u32, Ref, Ref) -> Ref;

const LEFT_DOWN: u32 = 1;
const RIGHT_DOWN: u32 = 3;
const KEY_DOWN: u32 = 10;
const FLAGS_CHANGED: u32 = 12;
const SCROLL: u32 = 22;
const OTHER_DOWN: u32 = 25;
/// What makes a shortcut of a modifier that is down.
const PRESSES: [u32; 5] = [LEFT_DOWN, RIGHT_DOWN, KEY_DOWN, SCROLL, OTHER_DOWN];
/// macOS turned it off, because it was slow or by itself.
const OFF: [u32; 2] = [0xffff_fffe, 0xffff_ffff];
const KEY_CODE: u32 = 9;

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(at: u32, place: u32, how: u32, mask: u64, call: Call, info: Ref) -> Ref;
    fn CGEventTapEnable(tap: Ref, on: bool);
    fn CGEventGetFlags(event: Ref) -> u64;
    fn CGEventSourceCounterForEventType(state: i32, kind: u32) -> u32;
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopCommonModes: Ref;
    fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run: Ref, source: Ref, mode: Ref);
    fn CFRunLoopRun();
}

/// What the hardware counted. The count of the session lacks what was taken.
fn count() -> Count {
    const HARDWARE: i32 = 1;
    // SAFETY: it takes two numbers and gives one.
    PRESSES.map(|kind| unsafe { CGEventSourceCounterForEventType(HARDWARE, kind) })
}

extern "C" fn hear(_: Ref, kind: u32, event: Ref, _: Ref) -> Ref {
    let Some(ears) = EARS.get() else { return event };
    let mut taps = held(&ears.taps);
    if OFF.contains(&kind) {
        taps.other();
        let tap = *held(&TAP) as Ref;
        if !tap.is_null() {
            // SAFETY: the tap lives as long as the process.
            unsafe { CGEventTapEnable(tap, true) };
        }
    } else if kind == FLAGS_CHANGED {
        // SAFETY: the event is alive during the call.
        let (code, flags) =
            unsafe { (CGEventGetIntegerValueField(event, KEY_CODE), CGEventGetFlags(event)) };
        let tapped = taps.change(code as u16, flags, Instant::now(), count());
        drop(taps);
        if let Some(code) = tapped.filter(|code| held(&ears.wanted).contains(code)) {
            (ears.heard)(code);
        }
    } else {
        taps.other();
    }
    event
}

/// Get ready to call `heard`. Nothing listens before someone wants a key.
pub fn on_tap(heard: impl Fn(u16) + Send + Sync + 'static) {
    let ears = Ears { taps: Mutex::default(), wanted: Mutex::default(), heard: Box::new(heard) };
    // The app calls it once.
    let _ = EARS.set(ears);
}

/// Listen for these keys from now on, in place of those before.
pub fn want(codes: BTreeSet<u16>) {
    static LISTENS: OnceLock<()> = OnceLock::new();
    let Some(ears) = EARS.get() else { return };
    let some = !codes.is_empty();
    *held(&ears.wanted) = codes;
    if some && LISTENS.set(()).is_ok() {
        thread::spawn(listen);
    }
}

fn listen() {
    // The first question shows the user where to allow it.
    let mut allowed = access::is_allowed(true);
    while !allowed {
        thread::sleep(LATER);
        allowed = access::is_allowed(false);
    }
    const SESSION: u32 = 1;
    const LAST: u32 = 1;
    const ONLY_LISTEN: u32 = 1;
    let mask = PRESSES.iter().fold(1_u64 << FLAGS_CHANGED, |mask, kind| mask | 1 << kind);
    // SAFETY: `hear` has the right shape and needs no `info`. The tap and its
    // source stay until the process ends, and the loop is that of this thread.
    unsafe {
        let mut tap = CGEventTapCreate(SESSION, LAST, ONLY_LISTEN, mask, hear, ptr::null_mut());
        while tap.is_null() {
            thread::sleep(LATER);
            tap = CGEventTapCreate(SESSION, LAST, ONLY_LISTEN, mask, hear, ptr::null_mut());
        }
        *held(&TAP) = tap as usize;
        let source = CFMachPortCreateRunLoopSource(ptr::null_mut(), tap, 0);
        CFRunLoopAddSource(CFRunLoopGetCurrent(), source, kCFRunLoopCommonModes);
        CGEventTapEnable(tap, true);
        CFRunLoopRun();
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
            assert_eq!(tap(&mut taps, &mut now, before, after), None, "{}", PRESSES[hidden]);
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

    #[test]
    fn a_name_is_a_key() {
        assert_eq!(code("left-cmd"), Some(55));
        assert_eq!(code("cmd"), None);
    }
}
