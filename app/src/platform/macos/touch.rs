//! A deep press on the trackpad and the extra buttons of a mouse, as keys that
//! the user can give to anything.
//!
//! What the user gives away must not reach the app too: a deep press would
//! still look up the word. So this stands in the way of the events of the
//! mouse, only of these, and only while the user wants one of them. It sees no
//! key of the keyboard.

// spec: docs/specs/shortcuts.md

use navgator_local::{
    access,
    strike::{self, Point},
};
use std::{
    collections::BTreeSet,
    ffi::c_void,
    ptr,
    sync::{Mutex, MutexGuard, OnceLock, PoisonError},
    thread,
    time::Duration,
};

/// Until the user allows it.
const LATER: Duration = Duration::from_secs(2);

/// The deep press. The buttons have the number that macOS gives them, after
/// this one.
const DEEP: u16 = 200;
const NAMES: &[(&str, u16)] =
    &[("force-click", DEEP), ("mouse-3", 202), ("mouse-4", 203), ("mouse-5", 204)];

pub fn code(name: &str) -> Option<u16> {
    NAMES.iter().find(|one| one.0 == name).map(|one| one.1)
}

/// What to do with an event of the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Pass,
    /// Nobody else gets it.
    Drop,
    /// The app forgets the click that began, and this one runs in its place.
    Take(u16),
    /// The same for a button that nobody got yet.
    Run(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    /// How deep the finger presses. 0 once it is up.
    Press(i64),
    LeftDown,
    LeftUp,
    LeftDragged,
    OtherDown(i64),
    OtherUp(i64),
}

/// Knows what is going on. Each press of the user goes through it once.
#[derive(Debug, Default)]
struct Fingers {
    wanted: BTreeSet<u16>,
    /// The left button is down, and the app knows of it.
    down: bool,
    /// We took the press: the rest of it belongs to nobody.
    taken: bool,
    others: BTreeSet<u16>,
}

impl Fingers {
    fn hear(&mut self, what: Heard) -> Verdict {
        let button = |number: i64| u16::try_from(number).ok().map(|number| DEEP + number);
        match what {
            Heard::LeftDown => {
                // The rest of an old press never came.
                (self.down, self.taken) = (true, false);
                Verdict::Pass
            }
            Heard::Press(2..) if self.taken => Verdict::Drop,
            Heard::Press(2..) if self.down && self.wanted.contains(&DEEP) => {
                self.taken = true;
                Verdict::Take(DEEP)
            }
            // The end has to arrive, or an app waits for it.
            Heard::Press(stage) if self.taken && stage > 0 => Verdict::Drop,
            Heard::Press(_) => Verdict::Pass,
            Heard::LeftDragged if self.taken => Verdict::Drop,
            Heard::LeftDragged => Verdict::Pass,
            Heard::LeftUp => {
                self.down = false;
                if std::mem::take(&mut self.taken) {
                    Verdict::Drop
                } else {
                    Verdict::Pass
                }
            }
            Heard::OtherDown(number) => match button(number) {
                Some(code) if self.wanted.contains(&code) => {
                    self.others.insert(code);
                    Verdict::Run(code)
                }
                _ => Verdict::Pass,
            },
            Heard::OtherUp(number) => match button(number) {
                Some(code) if self.others.remove(&code) => Verdict::Drop,
                _ => Verdict::Pass,
            },
        }
    }
}

type Tell = Box<dyn Fn(u16) + Send + Sync>;

struct Hands {
    fingers: Mutex<Fingers>,
    tell: Tell,
}

static HANDS: OnceLock<Hands> = OnceLock::new();
static TAP: Mutex<usize> = Mutex::new(0);

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Ref = *mut c_void;
type Call = extern "C" fn(Ref, u32, Ref, Ref) -> Ref;

const LEFT_DOWN: u32 = 1;
const LEFT_UP: u32 = 2;
const LEFT_DRAGGED: u32 = 6;
const OTHER_DOWN: u32 = 25;
const OTHER_UP: u32 = 26;
/// Everything of the trackpad. Apple does not document what is in it.
const GESTURE: u32 = 29;
/// What kind of gesture it is, and the number for a press.
const SORT: u32 = 110;
const PRESS: i64 = 32;
/// How deep a press is: 1 is a click, 2 the one below it.
const STAGE: u32 = 143;
const BUTTON: u32 = 3;
/// macOS turned the tap off, because it was slow or by itself.
const OFF: [u32; 2] = [0xffff_fffe, 0xffff_ffff];

#[link(name = "ApplicationServices", kind = "framework")]
extern "C" {
    fn CGEventTapCreate(at: u32, place: u32, how: u32, mask: u64, call: Call, info: Ref) -> Ref;
    fn CGEventTapEnable(tap: Ref, on: bool);
    fn CGEventTapPostEvent(proxy: Ref, event: Ref);
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, at: Point, button: u32) -> Ref;
    fn CGEventGetIntegerValueField(event: Ref, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: Ref, field: u32, value: i64);
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopCommonModes: Ref;
    fn CFMachPortCreateRunLoopSource(allocator: Ref, port: Ref, order: isize) -> Ref;
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(run: Ref, source: Ref, mode: Ref);
    fn CFRunLoopRun();
    fn CFRelease(what: *const c_void);
}

/// How the click ends that an app has seen, so that it does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// The finger goes up somewhere else. A link acts only when it is on it.
    Away,
    /// It moves there first: a button forgets the click only then.
    Moved,
    /// Where it is. A text takes everything up to another place as selected.
    Here,
}

impl End {
    fn on(role: Option<&str>) -> Self {
        match role {
            Some("AXTextArea" | "AXTextField" | "AXComboBox") => Self::Here,
            Some("AXButton" | "AXCheckBox" | "AXRadioButton" | "AXSwitch" | "AXSlider") => {
                Self::Moved
            }
            _ => Self::Away,
        }
    }
}

fn forget_click(proxy: Ref) {
    const NOWHERE: Point = Point { x: -20_000., y: -20_000. };
    let at = strike::pointer();
    let end = End::on(access::role_at(at.x, at.y).as_deref());
    let send = |kind: u32, at: Point| {
        // SAFETY: no source is allowed, and the event is released once.
        unsafe {
            let event = CGEventCreateMouseEvent(ptr::null_mut(), kind, at, 0);
            if !event.is_null() {
                CGEventSetIntegerValueField(event, strike::MARK, strike::OURS);
                CGEventTapPostEvent(proxy, event);
                CFRelease(event);
            }
        }
    };
    if end == End::Moved {
        send(LEFT_DRAGGED, NOWHERE);
    }
    send(LEFT_UP, if end == End::Here { at } else { NOWHERE });
}

extern "C" fn hear(proxy: Ref, kind: u32, event: Ref, _: Ref) -> Ref {
    if OFF.contains(&kind) {
        let tap = *held(&TAP) as Ref;
        if !tap.is_null() {
            // SAFETY: the tap lives as long as the process.
            unsafe { CGEventTapEnable(tap, true) };
        }
        return event;
    }
    // SAFETY: the event is alive during the call.
    let number = |field: u32| unsafe { CGEventGetIntegerValueField(event, field) };
    let heard = match kind {
        GESTURE if number(SORT) == PRESS => Heard::Press(number(STAGE)),
        // Most of them: two fingers that scroll.
        GESTURE => return event,
        _ if number(strike::MARK) == strike::OURS => return event,
        LEFT_DOWN => Heard::LeftDown,
        LEFT_UP => Heard::LeftUp,
        LEFT_DRAGGED => Heard::LeftDragged,
        OTHER_DOWN => Heard::OtherDown(number(BUTTON)),
        OTHER_UP => Heard::OtherUp(number(BUTTON)),
        _ => return event,
    };
    let Some(hands) = HANDS.get() else { return event };
    let verdict = held(&hands.fingers).hear(heard);
    match verdict {
        Verdict::Pass => event,
        Verdict::Drop => ptr::null_mut(),
        Verdict::Take(code) => {
            forget_click(proxy);
            (hands.tell)(code);
            ptr::null_mut()
        }
        Verdict::Run(code) => {
            (hands.tell)(code);
            ptr::null_mut()
        }
    }
}

/// Get ready to call `tell`. Nothing is in the way before someone wants it.
pub fn on_touch(tell: impl Fn(u16) + Send + Sync + 'static) {
    // The app calls it once.
    let _ = HANDS.set(Hands { fingers: Mutex::default(), tell: Box::new(tell) });
}

/// Take these from now on, in place of those before.
pub fn want(codes: BTreeSet<u16>) {
    static LISTENS: OnceLock<()> = OnceLock::new();
    let Some(hands) = HANDS.get() else { return };
    let some = !codes.is_empty();
    held(&hands.fingers).wanted = codes;
    let tap = *held(&TAP) as Ref;
    if !tap.is_null() {
        // Out of the way again when nobody wants anything.
        // SAFETY: the tap lives as long as the process.
        unsafe { CGEventTapEnable(tap, some) };
    } else if some && LISTENS.set(()).is_ok() {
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
    const FIRST: u32 = 0;
    const MAY_CHANGE: u32 = 0;
    let kinds = [LEFT_DOWN, LEFT_UP, LEFT_DRAGGED, OTHER_DOWN, OTHER_UP, GESTURE];
    let mask = kinds.iter().fold(0, |mask, kind| mask | 1_u64 << kind);
    // SAFETY: `hear` has the right shape and needs no `info`. The tap and its
    // source stay until the process ends, and the loop is that of this thread.
    unsafe {
        let make = || CGEventTapCreate(SESSION, FIRST, MAY_CHANGE, mask, hear, ptr::null_mut());
        let mut tap = make();
        while tap.is_null() {
            thread::sleep(LATER);
            tap = make();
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
    use Heard::*;
    use Verdict::*;

    fn all(wanted: &[&str], heard: &[Heard]) -> Vec<Verdict> {
        let wanted = wanted.iter().map(|name| code(name).expect("a name")).collect();
        let mut fingers = Fingers { wanted, ..Fingers::default() };
        heard.iter().map(|one| fingers.hear(*one)).collect()
    }

    // spec: docs/specs/shortcuts.md#7,8,10
    #[test]
    fn a_deep_press_is_taken_and_a_click_is_not() {
        let deep = [
            Press(1),
            LeftDown,
            Press(1),
            Press(2),
            Press(2),
            LeftDragged,
            Press(1),
            Press(0),
            LeftUp,
        ];
        let taken = [Pass, Pass, Pass, Take(200), Drop, Drop, Drop, Pass, Drop];
        assert_eq!(all(&["force-click"], &deep), taken);
        let click = [Press(1), LeftDown, Press(1), LeftDragged, Press(0), LeftUp];
        assert_eq!(all(&["force-click"], &click), [Pass; 6]);
        assert_eq!(all(&["mouse-4"], &deep), [Pass; 9], "nobody wants it");
    }

    #[test]
    fn the_next_click_is_whole_whatever_got_lost() {
        let lost = [LeftDown, Press(2), LeftDown, LeftDragged, LeftUp, LeftDown, Press(2), LeftUp];
        let verdicts = [Pass, Take(200), Pass, Pass, Pass, Pass, Take(200), Drop];
        assert_eq!(all(&["force-click"], &lost), verdicts);
        // A press without a click under it is none of ours.
        assert_eq!(all(&["force-click"], &[Press(2), Press(0)]), [Pass, Pass]);
    }

    // spec: docs/specs/shortcuts.md#8
    #[test]
    fn a_click_ends_as_its_place_needs_it() {
        assert_eq!(End::on(Some("AXButton")), End::Moved);
        assert_eq!(End::on(Some("AXTextArea")), End::Here);
        for role in [None, Some("AXLink"), Some("AXStaticText"), Some("AXWebArea")] {
            assert_eq!(End::on(role), End::Away, "{role:?}");
        }
    }

    // spec: docs/specs/shortcuts.md#7
    #[test]
    fn an_extra_button_goes_as_a_whole() {
        let heard = [OtherDown(3), OtherUp(3), OtherDown(4), OtherUp(4), OtherUp(3), OtherDown(-1)];
        assert_eq!(all(&["mouse-4"], &heard), [Run(203), Drop, Pass, Pass, Pass, Pass]);
    }
}
