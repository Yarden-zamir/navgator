//! Translate gpui keystrokes to the crossterm events that gator's keymap
//! resolves, so one `[keybindings]` config drives every front end.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use gator::keymap::KeyChord;
use gpui::Keystroke;

/// `None` for keys that gator has no name for.
pub fn key_event(keystroke: &Keystroke) -> Option<KeyEvent> {
    let mut modifiers = KeyModifiers::NONE;
    let held = keystroke.modifiers;
    for (on, modifier) in [
        (held.control, KeyModifiers::CONTROL),
        (held.alt, KeyModifiers::ALT),
        (held.shift, KeyModifiers::SHIFT),
        (held.platform, KeyModifiers::SUPER),
    ] {
        if on {
            modifiers.insert(modifier);
        }
    }
    let code = match keystroke.key.as_str() {
        "enter" => KeyCode::Enter,
        "escape" => KeyCode::Esc,
        "tab" => KeyCode::Tab,
        "space" => KeyCode::Char(' '),
        "backspace" => KeyCode::Backspace,
        "delete" => KeyCode::Delete,
        "insert" => KeyCode::Insert,
        "left" => KeyCode::Left,
        "right" => KeyCode::Right,
        "up" => KeyCode::Up,
        "down" => KeyCode::Down,
        "home" => KeyCode::Home,
        "end" => KeyCode::End,
        "pageup" => KeyCode::PageUp,
        "pagedown" => KeyCode::PageDown,
        "menu" => KeyCode::Menu,
        key => {
            let mut chars = key.chars();
            match (chars.next(), chars.next()) {
                (Some(only), None) if only.is_alphanumeric() => KeyCode::Char(only),
                (Some(only), None) => {
                    // Terminals report symbols such as "?" without Shift.
                    modifiers.remove(KeyModifiers::SHIFT);
                    let typed = keystroke
                        .key_char
                        .as_deref()
                        .and_then(|text| text.chars().next())
                        .filter(|_| !held.control && !held.alt && !held.platform);
                    KeyCode::Char(typed.unwrap_or(only))
                }
                _ => KeyCode::F(key.strip_prefix('f')?.parse().ok()?),
            }
        }
    };
    Some(KeyEvent::new(code, modifiers))
}

pub fn chord(keystroke: &Keystroke) -> Option<KeyChord> {
    key_event(keystroke).map(|event| KeyChord::new(event.code, event.modifiers))
}

/// The text that a keystroke types, or `None` for commands.
pub fn typed(keystroke: &Keystroke) -> Option<&str> {
    let held = keystroke.modifiers;
    if held.control || held.platform {
        return None;
    }
    keystroke
        .key_char
        .as_deref()
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
}

#[cfg(test)]
mod tests {
    use super::{chord, typed};
    use gpui::Keystroke;

    fn chord_of(source: &'static str) -> String {
        chord(&Keystroke::parse(source).expect("valid keystroke"))
            .expect("a known key")
            .as_str()
    }

    #[test]
    fn keystrokes_become_gator_chords() {
        assert_eq!(chord_of("enter"), "enter");
        assert_eq!(chord_of("ctrl-enter"), "ctrl+enter");
        assert_eq!(chord_of("ctrl-space"), "ctrl+space");
        assert_eq!(chord_of("cmd-shift-k"), "shift+super+k");
        assert_eq!(chord_of("escape"), "esc");
        assert_eq!(chord_of("f1"), "f1");
        assert_eq!(chord_of("f"), "f");
    }

    #[test]
    fn a_shifted_symbol_drops_shift() {
        let mut keystroke = Keystroke::parse("shift-/").expect("valid keystroke");
        keystroke.key_char = Some("?".to_string());
        assert_eq!(chord(&keystroke).expect("a known key").as_str(), "?");
        assert_eq!(typed(&keystroke), Some("?"));
    }

    #[test]
    fn commands_type_nothing() {
        assert_eq!(typed(&Keystroke::parse("ctrl-n").expect("valid")), None);
        assert_eq!(typed(&Keystroke::parse("cmd-c").expect("valid")), None);
    }
}
