//! A deep press on the trackpad and the extra buttons of a mouse, as keys that
//! the user can give to anything.
//!
//! What the user gives away must not reach the app too: a deep press would
//! still look up the word. So this stands in the way of the events of the
//! mouse, only of these, and only while the user wants one of them. It sees no
//! key of the keyboard.

// spec: docs/specs/shortcuts.md

use navgator_core::sync::Held;
use navgator_mac::{
    access,
    strike::{self, Stroke},
    tap::{self, At, Event, Tap},
};
use objc2_core_graphics::{CGEventField, CGEventType};
use objc2_foundation::NSPoint;
use std::{
    collections::BTreeSet,
    sync::{Mutex, OnceLock},
};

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
    /// Nobody knows what came meanwhile.
    Gap,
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
            Heard::Gap => {
                let wanted = std::mem::take(&mut self.wanted);
                *self = Self { wanted, ..Self::default() };
                Verdict::Pass
            }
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
/// Whoever turns it on or off holds the lock, also while they look at what is
/// wanted. The thread of the tap never asks for it.
static TAP: Mutex<Option<Tap>> = Mutex::new(None);

/// Everything of the trackpad. Apple does not document what is in it.
const GESTURE: CGEventType = CGEventType(29);
/// What kind of gesture it is, and the number for a press.
const SORT: CGEventField = CGEventField(110);
const PRESS: i64 = 32;
/// How deep a press is: 1 is a click, 2 the one below it.
const STAGE: CGEventField = CGEventField(143);
const KINDS: &[CGEventType] = &[
    CGEventType::LeftMouseDown,
    CGEventType::LeftMouseUp,
    CGEventType::LeftMouseDragged,
    CGEventType::OtherMouseDown,
    CGEventType::OtherMouseUp,
    GESTURE,
];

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

fn forget_click(event: &Event) {
    const NOWHERE: NSPoint = NSPoint::new(-20_000., -20_000.);
    let at = strike::pointer();
    let end = End::on(access::role_at(at.x, at.y).as_deref());
    let send = |kind: CGEventType, at: NSPoint| {
        if let Some(stroke) = Stroke::mouse(kind, at, 0) {
            event.send(&stroke);
        }
    };
    if end == End::Moved {
        send(CGEventType::LeftMouseDragged, NOWHERE);
    }
    send(CGEventType::LeftMouseUp, if end == End::Here { at } else { NOWHERE });
}

fn heard(event: &Event) -> Option<Heard> {
    let button = || event.number(CGEventField::MouseEventButtonNumber);
    Some(match event.kind {
        GESTURE if event.number(SORT) == PRESS => Heard::Press(event.number(STAGE)),
        // Most of them: two fingers that scroll.
        GESTURE => return None,
        _ if event.is_ours() => return None,
        CGEventType::LeftMouseDown => Heard::LeftDown,
        CGEventType::LeftMouseUp => Heard::LeftUp,
        CGEventType::LeftMouseDragged => Heard::LeftDragged,
        CGEventType::OtherMouseDown => Heard::OtherDown(button()),
        CGEventType::OtherMouseUp => Heard::OtherUp(button()),
        _ => return None,
    })
}

fn hear(what: tap::Heard) -> tap::Verdict {
    let (heard, event) = match &what {
        tap::Heard::Gap => (Some(Heard::Gap), None),
        tap::Heard::Event(event) => (heard(event), Some(event)),
    };
    let (Some(heard), Some(hands)) = (heard, HANDS.get()) else { return tap::Verdict::Pass };
    let verdict = hands.fingers.held().hear(heard);
    match verdict {
        Verdict::Pass => return tap::Verdict::Pass,
        Verdict::Drop => {}
        Verdict::Take(code) => {
            event.map(forget_click);
            (hands.tell)(code);
        }
        Verdict::Run(code) => (hands.tell)(code),
    }
    tap::Verdict::Drop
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
    let tap = TAP.held();
    hands.fingers.held().wanted = codes;
    if let Some(tap) = &*tap {
        // Out of the way again when nobody wants anything.
        tap.enable(some);
    } else if some && LISTENS.set(()).is_ok() {
        Tap::listen_once_allowed(At::InTheWay, KINDS.to_vec(), hear, |tap| {
            // The user can want nothing by now.
            let mut ours = TAP.held();
            tap.enable(!hands.fingers.held().wanted.is_empty());
            *ours = Some(tap);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Heard::*;
    use Verdict::*;

    // spec: docs/specs/shortcuts.md#7,8,10
    #[test]
    fn what_became_a_shortcut_reaches_no_app() {
        const DEEP: &str = "force-click";
        let (take, run) = (Take(200), Run(203));
        for (wanted, steps) in [
            (
                &[DEEP][..],
                &[
                    (Press(1), Pass),
                    (LeftDown, Pass),
                    (Press(1), Pass),
                    (Press(2), take),
                    (Press(2), Drop),
                    (LeftDragged, Drop),
                    (Press(1), Drop),
                    (Press(0), Pass),
                    (LeftUp, Drop),
                    // The next click is whole, and this press has none below it.
                    (LeftDown, Pass),
                    (LeftDragged, Pass),
                    (LeftUp, Pass),
                    (Press(2), Pass),
                    // Its end got lost.
                    (LeftDown, Pass),
                    (Press(2), take),
                    (LeftDown, Pass),
                    (LeftUp, Pass),
                ][..],
            ),
            (
                &["mouse-4"],
                &[(LeftDown, Pass), (Press(2), Pass), (LeftDragged, Pass), (LeftUp, Pass)],
            ),
            (
                &["mouse-4", DEEP],
                &[
                    (OtherDown(3), run),
                    (OtherUp(3), Drop),
                    (OtherDown(4), Pass),
                    (OtherUp(4), Pass),
                    (OtherUp(3), Pass),
                    (OtherDown(-1), Pass),
                    // What was held before a gap belongs to the app.
                    (OtherDown(3), run),
                    (Gap, Pass),
                    (OtherUp(3), Pass),
                    (LeftDown, Pass),
                    (Press(2), take),
                    (Gap, Pass),
                    (LeftDragged, Pass),
                    (LeftUp, Pass),
                    (OtherDown(3), run),
                ],
            ),
        ] {
            let wanted = wanted.iter().map(|name| code(name).unwrap()).collect();
            let mut fingers = Fingers { wanted, ..Fingers::default() };
            for (at, (heard, verdict)) in steps.iter().enumerate() {
                assert_eq!(fingers.hear(*heard), *verdict, "{at}: {heard:?}");
            }
        }
        for (role, end) in [
            (Some("AXButton"), End::Moved),
            (Some("AXTextArea"), End::Here),
            (Some("AXLink"), End::Away),
            (Some("AXWebArea"), End::Away),
            (None, End::Away),
        ] {
            assert_eq!(End::on(role), end, "{role:?}");
        }
    }
}
