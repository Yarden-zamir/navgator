//! The key that shows the panel from every app.

use crate::shell::Request;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use navgator_core::{command::Chord, config::Shortcut, problem::Problem};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};
use tokio::sync::mpsc::UnboundedSender;

struct Hotkeys {
    manager: GlobalHotKeyManager,
    current: Option<(Chord, HotKey)>,
    jumps: Vec<HotKey>,
}

/// What the keys of the user do, by the number of the key. macOS tells of a
/// key on a thread of its own.
static SHORTCUTS: Mutex<BTreeMap<u32, Shortcut>> = Mutex::new(BTreeMap::new());

thread_local! {
    static HOTKEYS: RefCell<Option<Hotkeys>> = const { RefCell::new(None) };
    static ASKED: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Start to listen. Call once, on the main thread.
pub fn listen(requests: UnboundedSender<Request>) -> Result<(), Problem> {
    let manager = GlobalHotKeyManager::new()
        .map_err(|error| Problem::new("There is no key from everywhere").because(error))?;
    HOTKEYS.set(Some(Hotkeys { manager, current: None, jumps: Vec::new() }));
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed {
            // A closed channel means that the app quits.
            let shortcuts = SHORTCUTS.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = requests.send(match shortcuts.get(&event.id) {
                Some(Shortcut::Search(text)) => Request::Search(text.clone()),
                Some(Shortcut::Run(doing)) => Request::Do(doing.clone()),
                None => Request::Toggle,
            });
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
        let Some(Hotkeys { manager, current, .. }) = hotkeys else {
            return Ok(());
        };
        let now = current.as_ref().map(|(chord, _)| chord);
        if now == chord.as_ref() {
            return Ok(());
        }
        let register = |chord: Chord| {
            let hotkey = system_hotkey(&chord)?;
            manager.register(hotkey).map_err(|error| error.to_string())?;
            Ok((chord, hotkey))
        };
        let next = chord.clone().map(register).transpose().map_err(|error: String| {
            let kept = now.map(|old| format!(" {} still works.", old.signs()));
            let refused = chord.map(|chord| chord.signs()).unwrap_or_default();
            Problem::new(format!("macOS does not give us the key {refused}"))
                .because(format!("{error}.{}", kept.unwrap_or_default()))
        })?;
        if let Some((_, old)) = std::mem::replace(current, next) {
            manager
                .unregister(old)
                .map_err(|error| Problem::new("The old key still works too").because(error))?;
        }
        Ok(())
    })
}

/// Use these keys. One that macOS refuses does not keep the others from
/// working.
pub fn set_shortcuts(wanted: &BTreeMap<String, Shortcut>) -> Result<(), Problem> {
    HOTKEYS.with_borrow_mut(|hotkeys| {
        let Some(hotkeys) = hotkeys else {
            return Ok(());
        };
        let mut wrong = Vec::new();
        for old in hotkeys.jumps.drain(..) {
            if let Err(error) = hotkeys.manager.unregister(old) {
                wrong.push(error.to_string());
            }
        }
        let mut known = BTreeMap::new();
        for (key, shortcut) in wanted {
            let hotkey = key.parse::<Chord>().map_err(|error| error.to_string());
            let hotkey = hotkey.and_then(|chord| system_hotkey(&chord));
            let ready = hotkey.and_then(|hotkey| {
                let result = hotkeys.manager.register(hotkey);
                result.map(|()| hotkey).map_err(|error| error.to_string())
            });
            match ready {
                Ok(hotkey) => {
                    known.insert(hotkey.id(), shortcut.clone());
                    hotkeys.jumps.push(hotkey);
                }
                Err(error) => wrong.push(format!("{key}: {error}")),
            }
        }
        *SHORTCUTS.lock().unwrap_or_else(PoisonError::into_inner) = known;
        match wrong.is_empty() {
            true => Ok(()),
            false => {
                Err(Problem::new("Some of your shortcuts do not work").because(wrong.join("\n")))
            }
        }
    })
}

fn system_hotkey(chord: &Chord) -> Result<HotKey, String> {
    let name = chord.key.as_str();
    let function = name.strip_prefix('f').is_some_and(|number| number.parse::<u8>().is_ok());
    let key = match name {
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
        _ => &match name.as_bytes() {
            _ if function => name.to_uppercase(),
            [b'a'..=b'z' | b'A'..=b'Z'] => format!("Key{}", name.to_uppercase()),
            [b'0'..=b'9'] => format!("Digit{name}"),
            _ => return Err("it cannot be used in every app".to_string()),
        },
    };
    let mods = chord.mods;
    if !(mods.cmd || mods.ctrl || mods.alt || function) {
        return Err("it needs cmd, ctrl or alt, or no other app gets the key".to_string());
    }
    [(mods.ctrl, "control"), (mods.alt, "alt"), (mods.shift, "shift"), (mods.cmd, "super")]
        .into_iter()
        .filter_map(|(held, name)| held.then_some(name))
        .chain([key])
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
        assert_eq!(hotkey("cmd+shift+k"), Ok("shift+super+KeyK".parse().expect("valid")));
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
