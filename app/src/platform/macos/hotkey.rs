//! The key that shows the panel from every app.

use crate::shell::Request;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use navgator_core::{command::Chord, problem::Problem};
use std::cell::RefCell;
use tokio::sync::mpsc::UnboundedSender;

struct Hotkeys {
    manager: GlobalHotKeyManager,
    current: Option<(Chord, HotKey)>,
}

thread_local! {
    static HOTKEYS: RefCell<Option<Hotkeys>> = const { RefCell::new(None) };
    static ASKED: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Start to listen. Call once, on the main thread.
pub fn listen(requests: UnboundedSender<Request>) -> Result<(), Problem> {
    let manager = GlobalHotKeyManager::new()
        .map_err(|error| Problem::new("There is no key from everywhere").because(error))?;
    HOTKEYS.set(Some(Hotkeys {
        manager,
        current: None,
    }));
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed {
            // A closed channel means that the app quits.
            let _ = requests.send(Request::Toggle);
        }
    }));
    Ok(())
}

/// The last key that the app wanted. A test has no other way to see it.
pub fn asked_hotkey() -> String {
    ASKED.with_borrow(Clone::clone)
}

/// Use this key in place of the current one. When macOS refuses it, the
/// current one stays. "off" is no key.
pub fn set_hotkey(text: &str) -> Result<(), Problem> {
    ASKED.set(text.to_string());
    let chord = match text {
        "off" | "none" | "" => None,
        text => Some(text.parse::<Chord>().map_err(|error| {
            Problem::new("The key of the app is no key").because(format!("app.hotkey: {error}"))
        })?),
    };
    HOTKEYS.with_borrow_mut(|hotkeys| {
        // A test or a second window listens to no key.
        let Some(hotkeys) = hotkeys else {
            return Ok(());
        };
        let current = hotkeys.current.as_ref().map(|(chord, _)| chord);
        if current == chord.as_ref() {
            return Ok(());
        }
        let next = match chord {
            None => None,
            Some(chord) => {
                let registered = system_hotkey(&chord).and_then(|hotkey| {
                    let result = hotkeys.manager.register(hotkey);
                    result.map(|()| hotkey).map_err(|error| error.to_string())
                });
                match registered {
                    Ok(hotkey) => Some((chord, hotkey)),
                    Err(error) => {
                        let kept = current.map(|old| format!(" {} still works.", old.signs()));
                        let title = format!("macOS does not give us the key {}", chord.signs());
                        let cause = format!("{error}.{}", kept.unwrap_or_default());
                        return Err(Problem::new(title).because(cause));
                    }
                }
            }
        };
        if let Some((_, old)) = std::mem::replace(&mut hotkeys.current, next) {
            hotkeys
                .manager
                .unregister(old)
                .map_err(|error| Problem::new("The old key still works too").because(error))?;
        }
        Ok(())
    })
}

fn system_hotkey(chord: &Chord) -> Result<HotKey, String> {
    let named = match chord.key.as_str() {
        "space" => "Space",
        "`" => "Backquote",
        "-" => "Minus",
        "=" => "Equal",
        "[" => "BracketLeft",
        "]" => "BracketRight",
        "\\" => "Backslash",
        ";" => "Semicolon",
        "'" => "Quote",
        "," => "Comma",
        "." => "Period",
        "/" => "Slash",
        "enter" => "Enter",
        "tab" => "Tab",
        "escape" => "Escape",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        _ => "",
    };
    let function = chord
        .key
        .strip_prefix('f')
        .is_some_and(|number| number.parse::<u8>().is_ok());
    let only = chord.key.chars().next().filter(|_| chord.key.len() == 1);
    let key = match only {
        _ if !named.is_empty() => named.to_string(),
        _ if function => chord.key.to_uppercase(),
        Some(letter) if letter.is_ascii_alphabetic() => {
            format!("Key{}", letter.to_ascii_uppercase())
        }
        Some(digit) if digit.is_ascii_digit() => format!("Digit{digit}"),
        _ => return Err("it cannot be used in every app".to_string()),
    };
    let mods = chord.mods;
    if !(mods.cmd || mods.ctrl || mods.alt || function) {
        return Err("it needs cmd, ctrl or alt, or no other app gets the key".to_string());
    }
    [
        (mods.ctrl, "control"),
        (mods.alt, "alt"),
        (mods.shift, "shift"),
        (mods.cmd, "super"),
    ]
    .into_iter()
    .filter_map(|(held, name)| held.then_some(name))
    .chain([key.as_str()])
    .collect::<Vec<_>>()
    .join("+")
    .parse()
    .map_err(|error| format!("{error:?}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hotkey(text: &str) -> Result<HotKey, String> {
        system_hotkey(&text.parse().expect("a key"))
    }

    #[test]
    fn keys_become_system_keys() {
        assert_eq!(hotkey("alt+space"), Ok("alt+Space".parse().expect("valid")));
        assert_eq!(
            hotkey("cmd+shift+k"),
            Ok("shift+super+KeyK".parse().expect("valid"))
        );
        assert!(hotkey("f13").is_ok());
        assert!(hotkey("alt+f").is_ok());
        assert!(hotkey("cmd+menu").is_err());
    }

    #[test]
    fn a_plain_key_stays_with_the_other_apps() {
        assert!(hotkey("j").is_err());
        assert!(hotkey("f").is_err());
        assert!(hotkey("shift+j").is_err());
    }
}
