//! From the keystrokes of gpui to the chords of the keymap.

use crate::platform;
use gpui::{Keystroke, Modifiers};
use navgator_core::command::{Chord, Mods};

pub fn mods(held: Modifiers) -> Mods {
    // Where the keyboard has no Command key, Control does its work.
    let control = platform::control_is_command();
    Mods {
        cmd: held.platform || (control && held.control),
        ctrl: held.control && !control,
        alt: held.alt,
        shift: held.shift,
    }
}

/// A key as this keyboard shows it.
pub fn signs(chord: &Chord) -> String {
    // None of our fonts has the usual signs for Enter and Backspace.
    let mut signs = chord.signs().replace('↵', "\u{f0311}").replace('⌫', "\u{f0b5c}");
    if platform::control_is_command() {
        for (sign, name) in [('⌃', "Ctrl "), ('⌥', "Alt "), ('⇧', "Shift "), ('⌘', "Ctrl ")]
        {
            signs = signs.replace(sign, name);
        }
    }
    signs
}

/// The ways to name a keystroke, best first. `cmd-shift-=` is also `cmd++`.
pub fn chords(keystroke: &Keystroke) -> Vec<Chord> {
    let mods = mods(keystroke.modifiers);
    let plain = Chord { mods, key: keystroke.key.to_lowercase() };
    let mut chords = vec![plain];
    let typed = keystroke.key_char.as_deref().or(match keystroke.key.as_str() {
        "=" if mods.shift => Some("+"),
        _ => None,
    });
    if let Some(sign) = typed.filter(|text| is_sign(text) && *text != keystroke.key) {
        chords.push(Chord { mods: Mods { shift: false, ..mods }, key: sign.to_string() });
    }
    chords
}

fn is_sign(text: &str) -> bool {
    let mut chars = text.chars();
    matches!((chars.next(), chars.next()), (Some(only), None) if !only.is_alphanumeric() && !only.is_whitespace() && !only.is_control())
}

/// The keystroke types text and does not command anything.
pub fn types(keystroke: &Keystroke) -> bool {
    let held = keystroke.modifiers;
    !held.control
        && !held.platform
        && keystroke
            .key_char
            .as_deref()
            .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keystrokes_have_the_names_of_the_config_and_commands_type_nothing() {
        for (source, typed, names, text) in [
            ("cmd-shift-k", None, "cmd+shift+k", false),
            ("escape", None, "escape", false),
            ("cmd-shift-=", None, "cmd+shift+= cmd++", false),
            ("shift-/", Some("?"), "shift+/ ?", true),
            ("a", Some("a"), "a", true),
            ("alt-a", Some("å"), "alt+a", true),
            ("cmd-a", Some("a"), "cmd+a", false),
            ("ctrl-a", Some("a"), "ctrl+a", false),
            ("tab", Some("\t"), "tab", false),
        ] {
            let mut key = Keystroke::parse(source).unwrap();
            key.key_char = typed.map(str::to_string);
            let all = chords(&key).iter().map(Chord::to_string).collect::<Vec<_>>();
            assert_eq!((all.join(" ").as_str(), types(&key)), (names, text), "{source}");
        }
    }
}
