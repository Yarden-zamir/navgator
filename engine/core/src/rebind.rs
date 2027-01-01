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
    use crate::{dice::cases, name::ActionName, plugin::Action};

    fn chord(text: &str) -> Chord {
        text.parse().expect("a key")
    }

    // spec: docs/specs/keys.md#1,2,7
    #[test]
    fn a_key_does_what_it_was_given_to_last() {
        let commands = Command::ALL.iter().map(|command| Bound::Command(*command));
        let built_ins = commands.clone().map(|bound| built_in(&bound).len()).sum::<usize>();
        assert_eq!(Keymap::default().all().count(), built_ins, "no two share one in one place");
        let best = Keymap::default().chord(Command::Actions).map(Chord::to_string);
        assert_eq!(best.as_deref(), Some("cmd+k"), "people expect cmd");
        // Many ids are those of commands.
        let actions = Command::ALL.iter().map(|command| command.id());
        let actions = actions.chain(["off", "fetch", "run:dev", "app:copy"]);
        let all = commands.chain(actions.map(|id| Bound::Action(ActionName::short("clips", id))));
        let all = all.collect::<Vec<_>>();
        let keys = ["cmd+k", "enter", "cmd+t", "cmd+z", "cmd+e", "cmd+-", "cmd+f12", "left"];
        cases(300, |dice| {
            let mut now = Keys::from([("Command+K".to_string(), "themes".to_string())]);
            for _ in 0..1 + dice.roll(6) {
                let (chord, wanted) = (chord(dice.pick(&keys)), dice.pick(&all));
                let before = Keymap::with(&now).expect("valid keys");
                let held = before.all().filter(|(_, have, _)| **have == chord);
                let held = held.map(|(_, _, bound)| bound).collect::<Vec<_>>();
                if dice.coin() && !held.is_empty() {
                    let from = *dice.pick(&held);
                    unbind(&mut now, &chord, from);
                    let keymap = Keymap::with(&now).expect("valid keys");
                    let has = *from != Bound::Off && keymap.chords(from).contains(&&chord);
                    assert_eq!(has, !can_unbind(&chord, from), "{chord} {from} {now:?}");
                    let panes = Command::ALL.iter().filter(|command| !command.place().is_above());
                    let comes_back =
                        panes.flat_map(|one| Keymap::built_in(*one)).any(|one| one == chord);
                    let says = !from.place().is_above() && comes_back;
                    assert_eq!(now.contains_key(&chord.to_string()), says, "{now:?}");
                    continue;
                }
                let owners = taken(&now, &chord, wanted);
                bind(&mut now, &chord, wanted);
                let keymap = Keymap::with(&now).expect("valid keys");
                assert_eq!(keymap.find(wanted.place(), &chord), Some(wanted), "{now:?}");
                for (at, _, bound) in before.all().filter(|(_, have, _)| **have == chord) {
                    let stays = keymap.all().any(|one| one == (at, &chord, bound));
                    let owner = owners.iter().find(|owner| (owner.at, &owner.bound) == (at, bound));
                    let is_told = owner.is_some_and(|owner| owner.stays == stays);
                    let says = bound == wanted || *bound == Bound::Off || is_told;
                    assert!(says || stays && owner.is_none(), "{chord} {wanted} {bound}");
                }
                let changed = !built_in(wanted).contains(&chord);
                assert!(!changed || is_changed(&keymap, wanted), "{chord} {wanted}");
                assert!(!is_changed(&Keymap::default(), wanted));
            }
            let mut some = now.values().map(|name| Bound::from(name.as_str()));
            if let Some(bound) = some.find(|bound| *bound != Bound::Off) {
                reset(&mut now, &bound);
                assert!(!is_changed(&Keymap::with(&now).expect("valid keys"), &bound));
            }
            all.iter().for_each(|bound| reset(&mut now, bound));
            assert!(now.is_empty(), "{now:?}");
        });
    }

    // spec: docs/specs/keys.md#7
    #[test]
    fn a_key_says_who_is_in_the_way() {
        let command = Bound::Command;
        for (key, wanted, owners) in [
            ("cmd+k", command(Command::Themes), "actions false"),
            ("enter", Bound::Action("open-t3".into()), "open false"),
            // Places that never meet share a key.
            ("cmd+k", command(Command::MenuPick), ""),
            // The settings take the keys of a menu, and theirs win.
            ("cmd+z", command(Command::MenuUp), "undo true"),
            ("cmd+e", command(Command::Undo), "edit-entry true"),
            // The zoom works above the panes too.
            ("cmd+-", command(Command::MenuUp), "smaller true"),
            ("cmd+z", command(Command::Bigger), "undo true"),
        ] {
            let who = taken(&Keys::new(), &chord(key), &wanted).into_iter();
            let who = who.map(|owner| format!("{} {}", owner.bound, owner.stays));
            assert_eq!(who.collect::<Vec<_>>().join(", "), owners, "{key} for {wanted}");
        }
        let off = Keys::from([("Shift+Cmd+=".to_string(), "off".to_string())]);
        for (keys, names, picked, owners) in [
            (&Keys::new(), ["cmd+shift+=", "cmd++"], "cmd++", 1),
            (&off, ["cmd+shift+=", "cmd++"], "cmd+shift+=", 0),
            (&Keys::new(), ["cmd+shift+8", "cmd+*"], "cmd+shift+8", 0),
        ] {
            let (key, taken) =
                pick(keys, &names.map(chord), &command(Command::Themes)).expect("one");
            assert_eq!((key, taken.len()), (chord(picked), owners));
        }
    }

    // spec: docs/specs/keys.md#1
    #[test]
    fn a_name_means_one_key_and_one_action() {
        for (text, back, signs) in [
            ("shift+cmd+k", "cmd+shift+k", "⇧⌘K"),
            ("Option+Up", "alt+up", "⌥↑"),
            ("ctrl++", "ctrl++", "⌃+"),
            ("esc", "escape", "esc"),
            ("+", "+", "+"),
            ("pagedown", "pagedown", "⇟"),
            ("left-cmd", "left-cmd", "left ⌘"),
        ] {
            let chord = chord(text);
            assert_eq!((chord.to_string().as_str(), chord.signs().as_str()), (back, signs));
        }
        for bad in ["", "cmd", "a+b", "cmd+"] {
            assert!(bad.parse::<Chord>().is_err(), "{bad}");
        }
        for (key, works) in [
            ("cmd+,", true),
            ("f24", true),
            ("ctrl+up", true),
            ("mouse-4", true),
            ("shift+a", false),
            ("f25", false),
            ("cmd+pageup", false),
            ("cmd+left-cmd", false),
            ("cmd+é", false),
        ] {
            assert_eq!(chord(key).deaf().is_none(), works, "{key}");
        }
        let all = [("clips", "copy"), ("dev", "run:dev"), ("tools", "copy"), ("run", "dev")];
        let all = all.map(|(plugin, id)| Action::new(id, "", "").of(plugin));
        for (name, found) in [
            ("copy", "clips tools"),
            ("tools:copy", "tools"),
            // The plugin `run` has an action `dev`, and that is its whole name.
            ("run:dev", "run"),
            ("dev:run:dev", "dev"),
            ("dev:copy", ""),
            ("cop", ""),
        ] {
            let name = ActionName::from(name);
            let plugins = name.all(&all).into_iter().map(|one| one.plugin.as_str());
            assert_eq!(plugins.collect::<Vec<_>>().join(" "), found);
            assert_eq!(name.find(&all), name.all(&all).first().copied());
            assert!(name.all(&all).iter().all(|one| name.fits(&one.plugin, &one.id)));
        }
    }
}
