//! Hears what the keyboard, the mouse and the trackpad send, before the apps do.
//!
//! macOS calls the listener for each event and waits for it, so it must be
//! quick.

use crate::{access, strike::Stroke};
use navgator_core::sync::Held;
use objc2_core_foundation::{kCFRunLoopCommonModes, CFMachPort, CFRetained, CFRunLoop};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType,
};
use std::{
    cell::OnceCell,
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr::{self, NonNull},
    sync::{mpsc, Arc, Mutex},
    thread,
    time::Duration,
};

/// Until the user allows it.
const LATER: Duration = Duration::from_secs(2);

/// Where it stands, and whether it can be in the way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// Where the keys come in, before macOS takes any. It only listens.
    Hardware,
    /// After all others that listen. It only listens.
    Last,
    /// Before the apps, and [`Verdict::Drop`] counts.
    InTheWay,
}

/// Whether the others get the event. It counts only for [`At::InTheWay`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    Drop,
}

pub enum Heard<'a> {
    Event(Event<'a>),
    /// The tap went off, because it was slow, by itself or by our own wish. When
    /// it is wanted, it is on again, and what came meanwhile is lost.
    Gap,
}

/// It lives as long as the call.
pub struct Event<'a> {
    pub kind: CGEventType,
    event: &'a CGEvent,
    proxy: CGEventTapProxy,
}

impl Event<'_> {
    pub fn number(&self, field: CGEventField) -> i64 {
        CGEvent::integer_value_field(Some(self.event), field)
    }

    /// The bits of the modifiers that are down, each side by itself.
    pub fn held(&self) -> u64 {
        CGEvent::flags(Some(self.event)).0
    }

    /// We pressed it for the user, and not they.
    pub fn is_ours(&self) -> bool {
        Stroke::is(self.event)
    }

    /// Send this to those that come after us, before the event itself.
    pub fn send(&self, stroke: &Stroke) {
        // SAFETY: the proxy is good for as long as the call, and so is `self`.
        unsafe { CGEvent::tap_post_event(self.proxy, Some(stroke.event())) };
    }

    pub(crate) fn raw(&self) -> &CGEvent {
        self.event
    }
}

type Hear = Box<dyn Fn(Heard) -> Verdict>;

struct Info {
    hear: Hear,
    port: OnceCell<CFRetained<CFMachPort>>,
    wanted: Arc<Wanted>,
}

/// Whether someone wants the tap. macOS tells the tap when it goes off, also
/// when we turned it off ourselves, and only a wanted one may come back.
#[derive(Default)]
struct Wanted(Mutex<bool>);

impl Wanted {
    /// `turn` runs under the lock, so that the last wish always wins.
    fn set(&self, on: bool, turn: impl FnOnce(bool)) {
        let mut wanted = self.0.held();
        *wanted = on;
        turn(on);
    }

    fn went_off(&self, turn: impl FnOnce(bool)) {
        let wanted = self.0.held();
        if *wanted {
            turn(true);
        }
    }
}

/// Listens until it goes.
pub struct Tap {
    port: CFRetained<CFMachPort>,
    run: CFRetained<CFRunLoop>,
    wanted: Arc<Wanted>,
}

// SAFETY: a port and a loop of Core Foundation can be used from every thread.
// Only the thread of the tap has what the port calls.
unsafe impl Send for Tap {}
// SAFETY: the same.
unsafe impl Sync for Tap {}

impl Drop for Tap {
    fn drop(&mut self) {
        self.enable(false);
        // Without its port the loop of the thread has nothing left and ends,
        // also when it did not start yet.
        self.port.invalidate();
        self.run.stop();
    }
}

impl Tap {
    /// Call `hear` for each event of these kinds from now on, on a thread of its
    /// own. `None` when macOS does not allow it.
    pub fn listen(
        at: At,
        kinds: &[CGEventType],
        hear: impl Fn(Heard) -> Verdict + Send + 'static,
    ) -> Option<Self> {
        let mask = kinds.iter().fold(0, |mask, kind| mask | 1_u64 << kind.0);
        let (send, tap) = mpsc::channel();
        let work = move || {
            let info = Info { hear: Box::new(hear), port: OnceCell::new(), wanted: Arc::default() };
            let made = open(at, mask, &info);
            let is_made = made.is_some();
            // When nobody waits any more, it goes at once and ends the loop.
            let _ = send.send(made);
            if is_made {
                CFRunLoop::run();
            }
        };
        let thread = thread::Builder::new().name("hear".to_string());
        thread.spawn(work).ok()?;
        tap.recv().ok()?
    }

    /// The same as soon as the user allows it, for as long as the app runs.
    /// `ready` gets the tap.
    pub fn listen_once_allowed(
        at: At,
        kinds: Vec<CGEventType>,
        hear: fn(Heard) -> Verdict,
        ready: impl FnOnce(Self) + Send + 'static,
    ) {
        thread::spawn(move || {
            // The first question shows the user where to allow it.
            let mut allowed = access::is_allowed(true);
            loop {
                if let Some(tap) = allowed.then(|| Self::listen(at, &kinds, hear)).flatten() {
                    return ready(tap);
                }
                thread::sleep(LATER);
                allowed = access::is_allowed(false);
            }
        });
    }

    /// Get out of the way, or back into it.
    pub fn enable(&self, on: bool) {
        self.wanted.set(on, |on| CGEvent::tap_enable(&self.port, on));
    }
}

/// A tap in the loop of this thread, which has to run for as long as `info`
/// lives.
fn open(at: At, mask: u64, info: &Info) -> Option<Tap> {
    let (place, order, how) = match at {
        At::Hardware => (
            CGEventTapLocation::HIDEventTap,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::ListenOnly,
        ),
        At::Last => (
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::ListenOnly,
        ),
        At::InTheWay => (
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
        ),
    };
    let at = ptr::from_ref(info).cast_mut().cast();
    // SAFETY: `called` has the right shape. Only the loop of this thread calls
    // it, and `listen` keeps `info` until that came to its end.
    let port = unsafe { CGEvent::tap_create(place, order, how, mask, Some(called), at) }?;
    let run = CFRunLoop::current()?;
    let source = CFMachPort::new_run_loop_source(None, Some(&port), 0)?;
    // SAFETY: a constant of Core Foundation.
    run.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    let _ = info.port.set(port.clone());
    let tap = Tap { port, run, wanted: Arc::clone(&info.wanted) };
    tap.enable(true);
    Some(tap)
}

unsafe extern "C-unwind" fn called(
    proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    info: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: see `open`.
    let info = unsafe { &*info.cast::<Info>() };
    let is_off =
        [CGEventType::TapDisabledByTimeout, CGEventType::TapDisabledByUserInput].contains(&kind);
    let heard = if is_off {
        if let Some(port) = info.port.get() {
            info.wanted.went_off(|on| CGEvent::tap_enable(port, on));
        }
        Heard::Gap
    } else {
        // SAFETY: the event is alive during the call.
        Heard::Event(Event { kind, event: unsafe { event.as_ref() }, proxy })
    };
    // A panic must not run through the code of macOS.
    let verdict = catch_unwind(AssertUnwindSafe(|| (info.hear)(heard)));
    match verdict {
        Ok(Verdict::Drop) if !is_off => ptr::null_mut(),
        _ => event.as_ptr(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dice::cases;
    use std::cell::Cell;

    // spec: docs/specs/shortcuts.md#10
    /// macOS answers each `off` with a message that the tap is off.
    #[test]
    fn a_tap_is_on_as_long_as_someone_wants_it() {
        cases(50, |dice| {
            let (wanted, is_on, mut wish) = (Wanted::default(), Cell::new(false), false);
            for _ in 0..8 {
                match dice.roll(2) {
                    0 => {
                        wish = dice.coin();
                        wanted.set(wish, |on| is_on.set(on));
                    }
                    _ => is_on.set(false),
                }
                wanted.went_off(|on| is_on.set(on));
                assert_eq!(is_on.get(), wish);
            }
        });
    }
}
