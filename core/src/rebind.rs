//! Changes to the `[keys]` of the config: give a key to something, take one
//! away, and go back to the built-in ones.

use crate::command::{Bound, Chord, Command, Keymap, Where};
use std::collections::BTreeMap;

pub type Keys = BTreeMap<String, String>;

const OFF: &str = "off";

/// The word for it in the config.
fn name(bound: &Bound) -> &str {
    match bound {
        Bound::Command(command) => command.id(),
        Bound::Action(id) => id,
        Bound::Off => OFF,
    }
}

/// Where a key of it counts.
pub fn place(bound: &Bound) -> Where {
    match bound {
        Bound::Command(command) => command.place(),
        Bound::Action(_) | Bound::Off => Where::Always,
    }
}

/// What this key does now in a place where it would get in the way of `wanted`.
pub fn taken(keymap: &Keymap, chord: &Chord, wanted: &Bound) -> Vec<(Where, Bound)> {
    let mine = place(wanted);
    let meets = |other: Where| {
        other == mine
            || (!mine.is_above() && !other.is_above())
                && (mine == Where::Always || other == Where::Always)
    };
    keymap
        .all()
        .filter(|(at, have, bound)| {
            *have == chord && meets(*at) && *bound != wanted && **bound != Bound::Off
        })
        .map(|(at, _, bound)| (at, bound.clone()))
        .collect()
}

/// Forget what the config says about a key, however it is written there.
fn forget(keys: &mut Keys, chord: &Chord) {
    keys.retain(|key, _| key.parse::<Chord>().as_ref() != Ok(chord));
}

/// Give a key to a command or an action. Who had it before loses it.
pub fn bind(keys: &mut Keys, chord: &Chord, wanted: &Bound) {
    forget(keys, chord);
    let known =
        matches!(wanted, Bound::Command(command) if Keymap::built_in(*command).contains(chord));
    if !known {
        keys.insert(chord.to_string(), name(wanted).to_string());
    }
}

/// Whether [`unbind`] can do it. "off" does not reach into menus and forms, so
/// their built-in keys stay.
pub fn can_unbind(chord: &Chord, from: &Bound) -> bool {
    match from {
        Bound::Command(command) if command.place().is_above() => {
            !Keymap::built_in(*command).contains(chord)
        }
        _ => true,
    }
}

/// Take a key away.
pub fn unbind(keys: &mut Keys, chord: &Chord) {
    forget(keys, chord);
    // Without a word in the config, a built-in key comes back.
    let comes_back = Command::ALL
        .iter()
        .any(|command| !command.place().is_above() && Keymap::built_in(*command).contains(chord));
    if comes_back {
        keys.insert(chord.to_string(), OFF.to_string());
    }
}

/// Back to the built-in keys. An action has none.
pub fn reset(keys: &mut Keys, bound: &Bound) {
    keys.retain(|_, have| have != name(bound));
    if let Bound::Command(command) = bound {
        for chord in Keymap::built_in(*command) {
            forget(keys, &chord);
        }
    }
}

/// It has other keys than the built-in ones.
pub fn is_changed(keymap: &Keymap, bound: &Bound) -> bool {
    let mut now = keymap
        .chords(bound)
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    let mut before = match bound {
        Bound::Command(command) => Keymap::built_in(*command),
        _ => Vec::new(),
    };
    now.sort();
    before.sort();
    now != before
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> Chord {
        text.parse().expect("a key")
    }

    fn shown(keys: &Keys, command: Command) -> Vec<String> {
        let keymap = Keymap::with(keys).expect("valid keys");
        let chords = keymap.chords(&Bound::Command(command));
        chords.into_iter().map(Chord::to_string).collect()
    }

    #[test]
    fn a_key_moves_and_comes_back() {
        let mut keys = Keys::new();
        let themes = Bound::Command(Command::Themes);
        let key = chord("cmd+k");
        let before = taken(&Keymap::default(), &key, &themes);
        assert_eq!(
            before,
            [(Where::Always, Bound::Command(Command::Actions))],
            "the other side of the conflict"
        );
        bind(&mut keys, &key, &themes);
        assert_eq!(shown(&keys, Command::Themes), ["cmd+k", "cmd+t"]);
        assert_eq!(shown(&keys, Command::Actions), ["ctrl+enter"]);
        let keymap = Keymap::with(&keys).expect("valid");
        assert!(is_changed(&keymap, &themes));

        reset(&mut keys, &Bound::Command(Command::Actions));
        assert!(keys.is_empty(), "{keys:?}");
        assert_eq!(shown(&keys, Command::Themes), ["cmd+t"]);
    }

    #[test]
    fn a_built_in_key_goes_only_with_a_word() {
        let mut keys = Keys::from([("Command+J".to_string(), "actions".to_string())]);
        unbind(&mut keys, &chord("cmd+j"));
        assert!(keys.is_empty(), "it was only in the config");
        unbind(&mut keys, &chord("cmd+t"));
        assert_eq!(keys["cmd+t"], "off");
        assert!(shown(&keys, Command::Themes).is_empty());
        bind(&mut keys, &chord("cmd+t"), &Bound::Command(Command::Themes));
        assert!(keys.is_empty(), "the built-in key needs no word");
    }

    #[test]
    fn places_that_never_meet_share_a_key() {
        let keymap = Keymap::default();
        let menu = Bound::Command(Command::MenuPick);
        assert!(taken(&keymap, &chord("cmd+k"), &menu).is_empty());
        let open = Bound::Action("open-t3".to_string());
        assert_eq!(
            taken(&keymap, &chord("enter"), &open),
            [(Where::List, Bound::Command(Command::Open))]
        );
        assert!(!can_unbind(&chord("enter"), &menu));
        assert!(can_unbind(&chord("ctrl+m"), &menu));
    }
}
