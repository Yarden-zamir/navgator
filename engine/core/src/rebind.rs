//! Changes to the `[keys]` of the config: give a key to something, take one
//! away, and go back to the built-in ones.

// spec: docs/specs/keys.md

pub use crate::command::Bound;
use crate::command::{Chord, Command, Keymap, Where};
use std::collections::{BTreeMap, BTreeSet};

pub type Keys = BTreeMap<String, String>;

/// What has a key already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub at: Where,
    pub bound: Bound,
    /// It keeps the key in its place, whoever else gets it.
    pub stays: bool,
}

/// An action has none.
fn built_in(bound: &Bound) -> Vec<Chord> {
    match bound {
        Bound::Command(command) => Keymap::built_in(*command),
        Bound::Action(_) | Bound::Off => Vec::new(),
    }
}

/// Commands of everywhere that also work in menus, forms and the settings.
fn works_above(bound: &Bound) -> bool {
    use Command::{Back, Bigger, Leave, NextPane, NormalSize, PreviousPane, Smaller};
    matches!(
        bound,
        Bound::Command(Back | Leave | Bigger | Smaller | NormalSize | NextPane | PreviousPane)
    )
}

/// There is a place where both would work.
fn meets(at: Where, bound: &Bound, mine: Where, wanted: &Bound) -> bool {
    match (at, mine) {
        _ if at == mine => true,
        // The settings take the keys of a menu too.
        (Where::Menu, Where::Settings) | (Where::Settings, Where::Menu) => true,
        (Where::Always, mine) if mine.is_above() => works_above(bound),
        (at, Where::Always) if at.is_above() => works_above(wanted),
        _ => at == Where::Always && !mine.is_above() || mine == Where::Always && !at.is_above(),
    }
}

/// Who gets in the way of `wanted` with this key, or would lose it.
pub fn taken(keys: &Keys, chord: &Chord, wanted: &Bound) -> Vec<Owner> {
    let mut then = keys.clone();
    bind(&mut then, chord, wanted);
    let then = Keymap::with(&then).unwrap_or_default();
    let stays = |at: Where, bound: &Bound| {
        let mut all = then.all();
        all.any(|(place, have, is)| place == at && have == chord && is == bound)
    };
    let mine = wanted.place();
    Keymap::with(keys)
        .unwrap_or_default()
        .all()
        .filter(|(_, have, bound)| *have == chord && *bound != wanted && **bound != Bound::Off)
        .map(|(at, _, bound)| Owner { at, bound: bound.clone(), stays: stays(at, bound) })
        .filter(|owner| !owner.stays || meets(owner.at, &owner.bound, mine, wanted))
        .collect()
}

/// A keystroke can have several names, best first. This is the one to give to
/// `wanted`, and who has it: the app takes the first name that it knows.
pub fn pick(keys: &Keys, chords: &[Chord], wanted: &Bound) -> Option<(Chord, Vec<Owner>)> {
    let keymap = Keymap::with(keys).unwrap_or_default();
    for chord in chords {
        let owners = taken(keys, chord, wanted);
        // The app looks at no other name behind one of these.
        let ends = keymap
            .all()
            .any(|(_, have, bound)| have == chord && (bound == wanted || *bound == Bound::Off));
        if ends || !owners.is_empty() {
            return Some((chord.clone(), owners));
        }
    }
    Some((chords.first()?.clone(), Vec::new()))
}

/// Forget what the config says about a key, however it is written there.
fn forget(keys: &mut Keys, chord: &Chord) {
    keys.retain(|key, _| key.parse::<Chord>().as_ref() != Ok(chord));
}

/// Give a key to a command or an action. Who had it before loses it.
pub fn bind(keys: &mut Keys, chord: &Chord, wanted: &Bound) {
    forget(keys, chord);
    if !built_in(wanted).contains(chord) {
        keys.insert(chord.to_string(), wanted.to_string());
    }
}

/// Whether [`unbind`] can do it. "off" does not reach into menus and forms, so
/// their built-in keys stay.
pub fn can_unbind(chord: &Chord, from: &Bound) -> bool {
    !from.place().is_above() || !built_in(from).contains(chord)
}

/// Take a key away from what has it.
pub fn unbind(keys: &mut Keys, chord: &Chord, from: &Bound) {
    forget(keys, chord);
    // The panes may have the same key for something else.
    if from.place().is_above() {
        return;
    }
    // Without a word in the config, a built-in key comes back.
    let comes_back = Command::ALL
        .iter()
        .any(|command| !command.place().is_above() && Keymap::built_in(*command).contains(chord));
    if comes_back {
        keys.insert(chord.to_string(), Bound::Off.to_string());
    }
}

/// Back to the built-in keys.
pub fn reset(keys: &mut Keys, bound: &Bound) {
    keys.retain(|_, have| Bound::from(have.as_str()) != *bound);
    for chord in built_in(bound) {
        forget(keys, &chord);
    }
}

/// It has other keys than the built-in ones.
pub fn is_changed(keymap: &Keymap, bound: &Bound) -> bool {
    let before = built_in(bound);
    keymap.chords(bound).into_iter().collect::<BTreeSet<_>>() != before.iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::name::ActionName;

    fn chord(text: &str) -> Chord {
        text.parse().expect("a key")
    }

    fn shown(keys: &Keys, command: Command) -> Vec<String> {
        let keymap = Keymap::with(keys).expect("valid keys");
        let chords = keymap.chords(&Bound::Command(command));
        chords.into_iter().map(Chord::to_string).collect()
    }

    /// Who has the key, and whether it stays there.
    fn who(keys: &Keys, key: &str, wanted: &Bound) -> Vec<(String, bool)> {
        let owners = taken(keys, &chord(key), wanted).into_iter();
        owners.map(|owner| (owner.bound.to_string(), owner.stays)).collect()
    }

    #[test]
    fn a_key_moves_and_comes_back() {
        let mut keys = Keys::new();
        let themes = Bound::Command(Command::Themes);
        bind(&mut keys, &chord("cmd+k"), &themes);
        assert_eq!(shown(&keys, Command::Themes), ["cmd+k", "cmd+t"]);
        assert_eq!(shown(&keys, Command::Actions), ["ctrl+enter"]);
        assert!(is_changed(&Keymap::with(&keys).expect("valid"), &themes));
        reset(&mut keys, &Bound::Command(Command::Actions));
        assert!(keys.is_empty(), "{keys:?}");
        assert!(!is_changed(&Keymap::default(), &themes));
    }

    #[test]
    fn a_built_in_key_goes_only_with_a_word() {
        let (actions, themes) = (Command::Actions, Bound::Command(Command::Themes));
        let mut keys = Keys::from([("Command+J".to_string(), "actions".to_string())]);
        unbind(&mut keys, &chord("cmd+j"), &Bound::Command(actions));
        assert!(keys.is_empty(), "it was only in the config");
        unbind(&mut keys, &chord("cmd+t"), &themes);
        assert_eq!(keys["cmd+t"], "off");
        assert!(shown(&keys, Command::Themes).is_empty());
        bind(&mut keys, &chord("cmd+t"), &themes);
        assert!(keys.is_empty(), "the built-in key needs no word");
        let menu = Bound::Command(Command::MenuPick);
        assert!(!can_unbind(&chord("enter"), &menu) && can_unbind(&chord("ctrl+m"), &menu));
    }

    // spec: docs/specs/keys.md#1
    #[test]
    fn a_new_key_does_what_it_was_given_to() {
        let commands = Command::ALL.iter().map(|command| Bound::Command(*command));
        // Many ids are those of commands.
        let actions = Command::ALL.iter().map(|command| command.id());
        let actions = actions.chain(["off", "fetch", "run:dev", "app:copy"]);
        let actions = actions.map(|id| Bound::Action(ActionName::short("clips", id)));
        for wanted in commands.chain(actions) {
            let mut keys = Keys::new();
            bind(&mut keys, &chord("cmd+f12"), &wanted);
            let keymap = Keymap::with(&keys).expect("valid keys");
            assert_eq!(keymap.at(&[wanted.place()], &chord("cmd+f12")), Some(&wanted), "{keys:?}");
            reset(&mut keys, &wanted);
            assert!(keys.is_empty(), "{keys:?}");
        }
    }

    // spec: docs/specs/keys.md#7
    #[test]
    fn a_key_says_who_loses_it_and_who_stays() {
        let command = Bound::Command;
        let undo = Keys::from([("cmd+t".to_string(), "undo".to_string())]);
        let none = Keys::new();
        for (keys, key, wanted, owners) in [
            (&none, "cmd+k", command(Command::Themes), vec![("actions", false)]),
            (&none, "enter", Bound::Action("open-t3".into()), vec![("open", false)]),
            // Places that never meet share a key.
            (&none, "cmd+k", command(Command::MenuPick), vec![]),
            // The settings take the keys of a menu, and theirs win.
            (&none, "cmd+z", command(Command::MenuUp), vec![("undo", true)]),
            (&none, "cmd+e", command(Command::Undo), vec![("edit-entry", true)]),
            // The zoom works above the panes too.
            (&none, "cmd+-", command(Command::MenuUp), vec![("smaller", true)]),
            (&none, "cmd+z", command(Command::Bigger), vec![("undo", true)]),
            // The config has one word for a key, so the one before loses it.
            (&undo, "cmd+t", command(Command::Sort), vec![("themes", false), ("undo", false)]),
        ] {
            let owners = owners.into_iter().map(|(name, stays)| (name.to_string(), stays));
            assert!(who(keys, key, &wanted).into_iter().eq(owners), "{key} for {wanted:?}");
        }
        // Taking it away again leaves the panes their key.
        let mut keys = undo;
        unbind(&mut keys, &chord("cmd+t"), &command(Command::Undo));
        assert!(keys.is_empty(), "{keys:?}");
    }

    // spec: docs/specs/keys.md#7
    #[test]
    fn a_keystroke_counts_under_each_of_its_names() {
        let off = Keys::from([("cmd+shift+=".to_string(), Bound::Off.to_string())]);
        for (keys, names, picked, owners) in [
            (Keys::new(), ["cmd+shift+=", "cmd++"], "cmd++", 1),
            (off, ["cmd+shift+=", "cmd++"], "cmd+shift+=", 0),
            (Keys::new(), ["cmd+shift+8", "cmd+*"], "cmd+shift+8", 0),
        ] {
            let themes = Bound::Command(Command::Themes);
            let (key, taken) = pick(&keys, &names.map(chord), &themes).expect("a name");
            assert_eq!((key, taken.len()), (chord(picked), owners));
        }
    }
}
