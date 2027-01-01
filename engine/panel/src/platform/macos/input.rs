//! The language of the keyboard while the panel is open.

use super::panel::is_offscreen;
use navgator_mac::layout::Source;
use std::cell::RefCell;

thread_local! {
    /// What the user had, and what we took in its place.
    static BEFORE: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
}

fn now() -> Option<String> {
    Source::now()?.id()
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
    let all = Source::all().into_iter().filter(Source::can_select);
    all.filter_map(|one| Some((one.id()?, one.name().or_else(|| one.id())?))).collect()
}

fn select(id: &str) -> bool {
    Source::all().iter().find(|one| one.id().as_deref() == Some(id)).is_some_and(Source::select)
}

/// Type with this layout from now on. Only on the main thread.
pub fn take(id: &str) {
    let Some(before) = now().filter(|now| now != id) else { return };
    if select(id) {
        BEFORE.set(Some((before, id.to_string())));
    }
}

/// Go back to what the user had, unless they chose another one meanwhile.
pub fn give_back() {
    let Some((before, ours)) = BEFORE.take() else { return };
    if now().as_deref() == Some(&ours) {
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
