//! What each key of the keyboard writes, in the layout that the user has now.

use dispatch2::DispatchQueue;
use navgator_core::sync::Held;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFData, CFDictionary, CFNotificationCenter,
    CFNotificationSuspensionBehavior, CFRetained, CFString, CFType, ConcreteType,
};
use std::{
    collections::BTreeMap,
    ffi::c_void,
    ptr::{self, NonNull},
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

type Given<T> = Option<NonNull<T>>;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;
    static kTISPropertyInputSourceID: &'static CFString;
    static kTISPropertyLocalizedName: &'static CFString;
    static kTISPropertyInputSourceCategory: &'static CFString;
    static kTISPropertyInputSourceIsSelectCapable: &'static CFString;
    static kTISCategoryKeyboardInputSource: &'static CFString;
    static kTISNotifySelectedKeyboardInputSourceChanged: &'static CFString;
    fn TISCopyCurrentKeyboardInputSource() -> Given<CFType>;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> Given<CFType>;
    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> Given<CFType>;
    fn TISCreateInputSourceList(wanted: Option<&CFDictionary>, all: u8) -> Given<CFArray<CFType>>;
    fn TISGetInputSourceProperty<'a>(source: &'a CFType, key: &CFString) -> Option<&'a CFType>;
    fn TISSelectInputSource(source: &CFType) -> i32;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        code: u16,
        action: u16,
        held: u32,
        board: u32,
        options: u32,
        dead: &mut u32,
        most: usize,
        count: &mut usize,
        text: *mut u16,
    ) -> i32;
}

/// A layout or another way to write, such as one for Japanese. Only the main
/// thread of an app may ask macOS for one.
pub struct Source(CFRetained<CFType>);

impl Source {
    /// # Safety
    /// The call gives a new object, and this is the main thread.
    unsafe fn copy(call: unsafe extern "C" fn() -> Given<CFType>) -> Option<Self> {
        call().map(|new| Self(CFRetained::from_raw(new)))
    }

    /// The one that the user writes with.
    pub fn now() -> Option<Self> {
        // SAFETY: the name says that it is a copy.
        unsafe { Self::copy(TISCopyCurrentKeyboardInputSource) }
    }

    /// Those for a keyboard that the user has turned on.
    pub fn all() -> Vec<Self> {
        // SAFETY: the list is new, and each thing in it is a source.
        let all = unsafe { TISCreateInputSourceList(None, 0).map(|all| CFRetained::from_raw(all)) };
        let all = all.into_iter().flatten().map(Self);
        // SAFETY: constants of Carbon.
        let (key, keyboard) =
            unsafe { (kTISPropertyInputSourceCategory, kTISCategoryKeyboardInputSource) };
        all.filter(|one| one.get::<CFString>(key) == Some(keyboard)).collect()
    }

    fn get<T: ConcreteType>(&self, key: &CFString) -> Option<&T> {
        // SAFETY: a property lives as long as its source.
        unsafe { TISGetInputSourceProperty(&self.0, key) }?.downcast_ref()
    }

    pub fn id(&self) -> Option<String> {
        // SAFETY: a constant of Carbon.
        Some(self.get::<CFString>(unsafe { kTISPropertyInputSourceID })?.to_string())
    }

    pub fn name(&self) -> Option<String> {
        // SAFETY: a constant of Carbon.
        Some(self.get::<CFString>(unsafe { kTISPropertyLocalizedName })?.to_string())
    }

    pub fn can_select(&self) -> bool {
        // SAFETY: a constant of Carbon.
        let can = self.get::<CFBoolean>(unsafe { kTISPropertyInputSourceIsSelectCapable });
        can.is_some_and(CFBoolean::as_bool)
    }

    /// The user writes with this one from now on.
    pub fn select(&self) -> bool {
        // SAFETY: a live source.
        unsafe { TISSelectInputSource(&self.0) == 0 }
    }

    /// What a key writes while these modifiers are down.
    fn writes(&self, code: u16, held: u32) -> Option<char> {
        // An accent that waits for its letter comes alone.
        const NO_DEAD: u32 = 1;
        let (mut dead, mut count, mut text) = (0, 0, [0_u16; 4]);
        // SAFETY: the data is a layout, and lives as long as the source. There is
        // room for four signs.
        let failed = unsafe {
            let layout = self.get::<CFData>(kTISPropertyUnicodeKeyLayoutData)?.byte_ptr();
            let (board, text) = (u32::from(LMGetKbdType()), text.as_mut_ptr());
            UCKeyTranslate(layout, code, 0, held, board, NO_DEAD, &mut dead, 4, &mut count, text)
        };
        let text = text.get(..count).filter(|_| failed == 0)?;
        // Enter, Escape and the arrows write signs that nobody sees.
        let first = char::decode_utf16(text.iter().copied()).next()?.ok()?;
        let is_private = ('\u{e000}'..='\u{f8ff}').contains(&first);
        (!first.is_control() && !is_private).then_some(first)
    }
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
    unsafe extern "C-unwind" fn changed(
        _: *mut CFNotificationCenter,
        _: *mut c_void,
        _: *const CFString,
        _: *const c_void,
        _: *const CFDictionary,
    ) {
        *NOW.held() = Some(Arc::new(read()));
    }
    let begin = || {
        *NOW.held() = Some(Arc::new(read()));
        let Some(center) = CFNotificationCenter::distributed_center() else { return };
        let at_once = CFNotificationSuspensionBehavior::DeliverImmediately;
        // SAFETY: the function stays, and nobody needs to be told apart.
        unsafe {
            let news = Some(kTISNotifySelectedKeyboardInputSourceChanged);
            center.add_observer(ptr::null(), Some(changed), news, ptr::null(), at_once);
        }
    };
    ONCE.call_once(|| DispatchQueue::main().exec_async(begin));
}

/// Only on the main thread.
fn read() -> Layout {
    const CMD: u32 = 1;
    const SHIFT: u32 = 2;
    // SAFETY: the names say that they are copies.
    let [own, latin] = unsafe {
        [
            Source::copy(TISCopyCurrentKeyboardLayoutInputSource),
            Source::copy(TISCopyCurrentASCIICapableKeyboardLayoutInputSource),
        ]
    };
    let layout = (0..128).map(|code| {
        let own = |held| own.as_ref()?.writes(code, held);
        let latin = latin.as_ref().and_then(|latin| latin.writes(code, 0));
        (code, Writes { plain: own(0), shift: own(SHIFT), cmd: own(CMD), latin })
    });
    Layout(layout.filter(|(_, all)| *all != Writes::default()).collect())
}
