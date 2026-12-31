//! The language of the keyboard while the panel is open.

use super::panel::is_offscreen;
use objc2::rc::Retained;
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
use std::{cell::RefCell, ffi::c_void};

type Ref = *const c_void;

#[link(name = "Carbon", kind = "framework")]
extern "C" {
    static kTISPropertyInputSourceID: Ref;
    static kTISPropertyLocalizedName: Ref;
    static kTISPropertyInputSourceCategory: Ref;
    static kTISPropertyInputSourceIsSelectCapable: Ref;
    static kTISCategoryKeyboardInputSource: Ref;
    fn TISCopyCurrentKeyboardInputSource() -> Ref;
    fn TISCreateInputSourceList(wanted: Ref, all: u8) -> Ref;
    fn TISGetInputSourceProperty(source: Ref, key: Ref) -> Ref;
    fn TISSelectInputSource(source: Ref) -> i32;
    fn CFRelease(what: Ref);
}

thread_local! {
    /// What the user had, and what we took in its place.
    static BEFORE: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

fn current() -> Option<String> {
    // SAFETY: a copy belongs to us, and its name lives as long as it does.
    unsafe {
        let source = TISCopyCurrentKeyboardInputSource();
        if source.is_null() {
            return None;
        }
        let name = TISGetInputSourceProperty(source, kTISPropertyInputSourceID).cast::<NSString>();
        let name = name.as_ref().map(ToString::to_string);
        CFRelease(source);
        name
    }
}

/// The layouts that the user has turned on, by their ids and names. Only on the
/// main thread.
pub fn layouts() -> Vec<(String, String)> {
    if is_offscreen() {
        // A test must not depend on the keyboards of this Mac.
        let made_up =
            [("com.apple.keylayout.ABC", "ABC"), ("com.apple.keylayout.Dvorak", "Dvorak")];
        return made_up.map(|(id, name)| (id.to_string(), name.to_string())).to_vec();
    }
    // SAFETY: the list belongs to us, and holds its sources until it goes. Each
    // property has the type that its name in Carbon says.
    unsafe {
        let key = &*kTISPropertyInputSourceCategory.cast::<NSString>();
        let keyboards = &*kTISCategoryKeyboardInputSource.cast::<NSString>();
        let wanted = NSDictionary::from_slices(&[key], &[keyboards]);
        let list = TISCreateInputSourceList(Retained::as_ptr(&wanted).cast(), 0);
        let Some(all) = list.cast::<NSArray>().as_ref() else { return Vec::new() };
        let text = |source: Ref, key: Ref| {
            let text = TISGetInputSourceProperty(source, key).cast::<NSString>();
            text.as_ref().map(ToString::to_string)
        };
        let can = |source: Ref| {
            let can = TISGetInputSourceProperty(source, kTISPropertyInputSourceIsSelectCapable);
            can.cast::<NSNumber>().as_ref().is_some_and(NSNumber::as_bool)
        };
        let all = all.iter().filter_map(|source| {
            let source = Retained::as_ptr(&source).cast();
            let id = text(source, kTISPropertyInputSourceID).filter(|_| can(source))?;
            let name = text(source, kTISPropertyLocalizedName).unwrap_or_else(|| id.clone());
            Some((id, name))
        });
        let all = all.collect();
        CFRelease(list);
        all
    }
}

fn select(id: &str) -> bool {
    // SAFETY: the list belongs to us, and holds its sources until it goes.
    unsafe {
        let key = &*kTISPropertyInputSourceID.cast::<NSString>();
        let wanted = NSDictionary::from_slices(&[key], &[&*NSString::from_str(id)]);
        let list = TISCreateInputSourceList(Retained::as_ptr(&wanted).cast(), 0);
        let Some(all) = list.cast::<NSArray>().as_ref() else { return false };
        let done = all
            .iter()
            .next()
            .is_some_and(|source| TISSelectInputSource(Retained::as_ptr(&source).cast()) == 0);
        CFRelease(list);
        done
    }
}

/// Type with this layout from now on. Only on the main thread.
pub fn take(id: &str) {
    let Some(now) = current().filter(|now| now != id) else { return };
    if select(id) {
        BEFORE.set(Some((now, id.to_string())));
    }
}

/// Go back to what the user had, unless they chose another one meanwhile.
pub fn give_back() {
    let Some((before, ours)) = BEFORE.take() else { return };
    if current().as_deref() == Some(&ours) {
        select(&before);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a look: it selects nothing.
    #[test]
    fn this_mac_has_a_layout() {
        let all = layouts();
        assert!(!all.is_empty());
        assert!(all.iter().all(|(id, name)| id.contains('.') && !name.is_empty()), "{all:?}");
    }
}
