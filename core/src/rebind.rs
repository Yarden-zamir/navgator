//! Changes to the `[keys]` of the config: give a key to something, take one
//! away, and go back to the built-in ones.

pub use crate::command::Bound;
use crate::command::{Chord, Command, Keymap, Where};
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

/// What has a key already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Owner {
    pub at: Where,
    pub bound: Bound,
    /// It keeps the key in its place, whoever else gets it.
    pub stays: bool,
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
    let mine = place(wanted);
    Keymap::with(keys)
        .unwrap_or_default()
        .all()
        .filter(|(_, have, bound)| *have == chord && *bound != wanted && **bound != Bound::Off)
        .map(|(at, _, bound)| Owner {
            at,
            bound: bound.clone(),
            stays: stays(at, bound),
        })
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

/// Take a key away from what has it.
pub fn unbind(keys: &mut Keys, chord: &Chord, from: &Bound) {
    forget(keys, chord);
    // The panes may have the same key for something else.
    if place(from).is_above() {
        return;
    }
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
        let owner = |at, command, stays| Owner {
            at,
            bound: Bound::Command(command),
            stays,
        };
        assert_eq!(
            taken(&keys, &key, &themes),
            [owner(Where::Always, Command::Actions, false)],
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
        unbind(
            &mut keys,
            &chord("cmd+j"),
            &Bound::Command(Command::Actions),
        );
        assert!(keys.is_empty(), "it was only in the config");
        unbind(&mut keys, &chord("cmd+t"), &Bound::Command(Command::Themes));
        assert_eq!(keys["cmd+t"], "off");
        assert!(shown(&keys, Command::Themes).is_empty());
        bind(&mut keys, &chord("cmd+t"), &Bound::Command(Command::Themes));
        assert!(keys.is_empty(), "the built-in key needs no word");
    }

    #[test]
    fn places_that_never_meet_share_a_key() {
        let keys = Keys::new();
        let menu = Bound::Command(Command::MenuPick);
        assert!(taken(&keys, &chord("cmd+k"), &menu).is_empty());
        let open = Bound::Action("open-t3".to_string());
        let enter = taken(&keys, &chord("enter"), &open);
        assert_eq!(enter.len(), 1, "{enter:?}");
        assert_eq!(
            (enter[0].at, &enter[0].bound),
            (Where::List, &Bound::Command(Command::Open))
        );
        assert!(!can_unbind(&chord("enter"), &menu));
        assert!(can_unbind(&chord("ctrl+m"), &menu));
    }

    #[test]
    fn places_that_meet_say_who_stays() {
        let command = Bound::Command;
        let who = |keys: &Keys, key: &str, wanted: Command| {
            let all = taken(keys, &chord(key), &command(wanted)).into_iter();
            all.map(|one| (name(&one.bound).to_string(), one.stays))
                .collect::<Vec<_>>()
        };
        let one = |name: &str, stays| vec![(name.to_string(), stays)];
        let none = Keys::new();
        // The settings take the keys of a menu, and theirs win.
        assert_eq!(who(&none, "cmd+z", Command::MenuUp), one("undo", true));
        assert_eq!(who(&none, "cmd+e", Command::Undo), one("edit-entry", true));
        // The zoom works above the panes too.
        assert_eq!(who(&none, "cmd+-", Command::MenuUp), one("smaller", true));
        assert_eq!(who(&none, "cmd+z", Command::Bigger), one("undo", true));
        // The config has one word for a key, so the one before loses it.
        let undo = Keys::from([("cmd+t".to_string(), "undo".to_string())]);
        assert_eq!(who(&undo, "cmd+t", Command::Sort)[0].0, "themes");
        assert!(who(&undo, "cmd+t", Command::Sort).contains(&("undo".into(), false)));
        // Taking it away again leaves the panes their key.
        let mut keys = undo;
        unbind(&mut keys, &chord("cmd+t"), &command(Command::Undo));
        assert!(keys.is_empty(), "{keys:?}");
    }

    #[test]
    fn a_keystroke_counts_under_each_of_its_names() {
        let both = [chord("cmd+shift+="), chord("cmd++")];
        let themes = Bound::Command(Command::Themes);
        let (key, owners) = pick(&Keys::new(), &both, &themes).expect("a name");
        assert_eq!((key, owners.len()), (chord("cmd++"), 1));
        let off = Keys::from([("cmd+shift+=".to_string(), OFF.to_string())]);
        let (key, owners) = pick(&off, &both, &themes).expect("a name");
        assert_eq!((key, owners.len()), (chord("cmd+shift+="), 0));
        let free = [chord("cmd+shift+8"), chord("cmd+*")];
        let (key, owners) = pick(&Keys::new(), &free, &themes).expect("a name");
        assert_eq!((key, owners.len()), (chord("cmd+shift+8"), 0));
    }
}
