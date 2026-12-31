//! What each key of the keyboard writes, in the layout that the user has now.

use navgator_core::sync::Held;
use std::{
    collections::BTreeMap,
    ffi::c_void,
    ptr,
    sync::{Arc, Mutex, Once},
};

/// What one key writes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Writes {
    pub plain: Option<char>,
    pub shift: Option<char>,
    /// While Command is down. Some layouts have other letters then.
    pub cmd: Option<char>,
    /// In the layout for Latin letters that goes with it. A shortcut is called
    /// by this one, also while the user writes Hebrew.
    pub latin: Option<char>,
}

/// By the places of the keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout(pub BTreeMap<u16, Writes>);

type Ref = *const c_void;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: Ref;
    static kTISNotifySelectedKeyboardInputSourceChanged: Ref;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> Ref;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> Ref;
    fn TISGetInputSourceProperty(source: Ref, key: Ref) -> Ref;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        code: u16,
        action: u16,
        held: u32,
        board: u32,
        options: u32,
        dead: *mut u32,
        most: usize,
        count: *mut usize,
        text: *mut u16,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CFRelease(what: *mut c_void);
    fn CFNotificationCenterGetDistributedCenter() -> Ref;
    fn CFNotificationCenterAddObserver(
        center: Ref,
        observer: Ref,
        call: extern "C" fn(Ref, *mut c_void, Ref, Ref, Ref),
        name: Ref,
        object: Ref,
        how: isize,
    );
}

extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(queue: *const c_void, info: *mut c_void, work: extern "C" fn(*mut c_void));
}

static NOW: Mutex<Option<Arc<Layout>>> = Mutex::new(None);

/// The one of this moment. `None` before macOS told it.
pub fn now() -> Option<Arc<Layout>> {
    NOW.held().clone()
}

/// Learn it, and each other one that the user chooses from then on. Only the
/// main thread of an app may ask macOS for it, so it comes a little later.
pub fn follow() {
    static ONCE: Once = Once::new();
    extern "C" fn changed(_: Ref, _: *mut c_void, _: Ref, _: Ref, _: Ref) {
        *NOW.held() = Some(Arc::new(read()));
    }
    extern "C" fn begin(_: *mut c_void) {
        *NOW.held() = Some(Arc::new(read()));
        // SAFETY: the function stays, and nobody needs to be told apart.
        unsafe {
            CFNotificationCenterAddObserver(
                CFNotificationCenterGetDistributedCenter(),
                ptr::null(),
                changed,
                kTISNotifySelectedKeyboardInputSourceChanged,
                ptr::null(),
                // At once.
                4,
            );
        }
    }
    // SAFETY: the main queue is always there, and `begin` needs no info.
    ONCE.call_once(|| unsafe {
        dispatch_async_f(ptr::addr_of!(_dispatch_main_q), ptr::null_mut(), begin);
    });
}

/// Only on the main thread.
fn read() -> Layout {
    // SAFETY: a copy belongs to us until the end, and the bytes to the copy.
    unsafe {
        let (own, latin) = (
            TISCopyCurrentKeyboardLayoutInputSource(),
            TISCopyCurrentASCIICapableKeyboardLayoutInputSource(),
        );
        let layout = (0..128).map(|code| {
            let writes = Writes {
                plain: writes(own, code, 0),
                shift: writes(own, code, SHIFT),
                cmd: writes(own, code, CMD),
                latin: writes(latin, code, 0),
            };
            (code, writes)
        });
        let layout = Layout(layout.filter(|(_, all)| *all != Writes::default()).collect());
        for source in [own, latin] {
            if !source.is_null() {
                CFRelease(source.cast_mut());
            }
        }
        layout
    }
}

const CMD: u32 = 1;
const SHIFT: u32 = 2;

/// # Safety
/// `source` is null or a live input source, and this is the main thread.
unsafe fn writes(source: Ref, code: u16, held: u32) -> Option<char> {
    if source.is_null() {
        return None;
    }
    let data = TISGetInputSourceProperty(source, kTISPropertyUnicodeKeyLayoutData);
    if data.is_null() {
        return None;
    }
    let (mut dead, mut count, mut text) = (0, 0, [0_u16; 4]);
    // An accent that waits for its letter comes alone.
    const NO_DEAD: u32 = 1;
    let layout = CFDataGetBytePtr(data);
    let board = u32::from(LMGetKbdType());
    let (dead, count_at) = (&raw mut dead, &raw mut count);
    let text_at = text.as_mut_ptr();
    let failed = UCKeyTranslate(layout, code, 0, held, board, NO_DEAD, dead, 4, count_at, text_at);
    if failed != 0 {
        return None;
    }
    let text = text.get(..count)?;
    // Enter, Escape and the arrows write signs that nobody sees.
    let first = char::decode_utf16(text.iter().copied()).next()?.ok()?;
    let is_private = ('\u{e000}'..='\u{f8ff}').contains(&first);
    (!first.is_control() && !is_private).then_some(first)
}
