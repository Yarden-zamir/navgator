//! The key that shows the panel from every app.

// spec: docs/specs/shortcuts.md

use super::{lone, panel, touch};
use crate::shell::Request;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use navgator_core::{
    command::{Chord, Mods},
    config::Shortcut,
    problem::Problem,
};
use navgator_mac::{access, strike};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, PoisonError},
};
use tokio::sync::mpsc::UnboundedSender;

struct Hotkeys {
    manager: GlobalHotKeyManager,
    current: Option<(Chord, Key)>,
    jumps: Vec<Key>,
}

/// A key of the system, or a modifier that comes alone.
#[derive(Clone, Copy)]
enum Key {
    System(HotKey),
    Lone(u16),
    Touch(u16),
}

impl Key {
    fn of(chord: &Chord) -> Result<Self, String> {
        let alone = chord.mods == Mods::default();
        match (lone::code(&chord.key), touch::code(&chord.key)) {
            (Some(code), _) if alone => Ok(Self::Lone(code)),
            (_, Some(code)) if alone => Ok(Self::Touch(code)),
            (None, None) => system_hotkey(chord).map(Self::System),
            _ => Err("it takes no other key with it".to_string()),
        }
    }

    fn id(self) -> u32 {
        match self {
            Self::System(key) => key.id(),
            Self::Lone(code) | Self::Touch(code) => u32::from(code),
        }
    }
}

impl Hotkeys {
    fn register(&self, key: Key) -> Result<(), String> {
        match key {
            Key::System(key) => self.manager.register(key).map_err(|error| error.to_string()),
            Key::Lone(_) | Key::Touch(_) => Ok(()),
        }
    }

    fn unregister(&self, key: Key) -> Result<(), String> {
        match key {
            Key::System(key) => self.manager.unregister(key).map_err(|error| error.to_string()),
            Key::Lone(_) | Key::Touch(_) => Ok(()),
        }
    }

    /// Tell the listeners which modifiers count alone, and what the fingers do.
    fn listen(&self) {
        let (mut lone, mut touch) = (BTreeSet::new(), BTreeSet::new());
        for key in self.current.iter().map(|(_, key)| key).chain(&self.jumps) {
            match key {
                Key::Lone(code) => drop(lone.insert(*code)),
                Key::Touch(code) => drop(touch.insert(*code)),
                Key::System(_) => {}
            }
        }
        lone::want(lone);
        touch::want(touch);
    }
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
    let pressed = move |id: u32| {
        let shortcuts = SHORTCUTS.lock().unwrap_or_else(PoisonError::into_inner);
        // A closed channel means that the app quits.
        let _ = requests.send(match shortcuts.get(&id) {
            Some(Shortcut::Search(text)) if text.trim().is_empty() => Request::Toggle,
            Some(Shortcut::Search(text)) => Request::Search(text.clone()),
            Some(Shortcut::Run(doing)) => Request::Do(doing.clone()),
            Some(Shortcut::Press(keys)) => Request::Press(keys.press.clone()),
            None => Request::Toggle,
        });
    };
    let (alone, touched) = (pressed.clone(), pressed.clone());
    lone::on_tap(move |code| alone(u32::from(code)));
    touch::on_touch(move |code| touched(u32::from(code)));
    GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
        if event.state == HotKeyState::Pressed {
            pressed(event.id);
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
        let now = hotkeys.current.as_ref().map(|(chord, _)| chord.clone());
        if now == chord {
            return Ok(());
        }
        let register = |chord: Chord| {
            let key = Key::of(&chord)?;
            hotkeys.register(key)?;
            Ok((chord, key))
        };
        let next = chord.clone().map(register).transpose().map_err(|error: String| {
            let kept = now.map(|old| format!(" {} still works.", old.signs()));
            let refused = chord.map(|chord| chord.signs()).unwrap_or_default();
            Problem::new(format!("macOS does not give us the key {refused}"))
                .because(format!("{error}.{}", kept.unwrap_or_default()))
        })?;
        let old = std::mem::replace(&mut hotkeys.current, next);
        hotkeys.listen();
        old.map_or(Ok(()), |(_, old)| {
            let result = hotkeys.unregister(old);
            result.map_err(|error| Problem::new("The old key still works too").because(error))
        })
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
        for old in std::mem::take(&mut hotkeys.jumps) {
            wrong.extend(hotkeys.unregister(old).err());
        }
        let mut known = BTreeMap::new();
        for (key, shortcut) in wanted {
            let hotkey = key.parse::<Chord>().map_err(|error| error.to_string());
            let hotkey = hotkey.and_then(|chord| Key::of(&chord));
            let ready = hotkey.and_then(|hotkey| hotkeys.register(hotkey).map(|()| hotkey));
            match ready {
                Ok(hotkey) => {
                    known.insert(hotkey.id(), shortcut.clone());
                    hotkeys.jumps.push(hotkey);
                }
                Err(error) => wrong.push(format!("{key}: {error}")),
            }
        }
        *SHORTCUTS.lock().unwrap_or_else(PoisonError::into_inner) = known;
        hotkeys.listen();
        match wrong.is_empty() {
            true => Ok(()),
            false => {
                Err(Problem::new("Some of your shortcuts do not work").because(wrong.join("\n")))
            }
        }
    })
}

/// Press other keys in place of the one that the user pressed.
pub fn press(keys: &str) -> Result<(), Problem> {
    let chord = keys.parse::<Chord>();
    let chord =
        chord.map_err(|error| Problem::new("The shortcut presses nothing").because(error))?;
    if panel::is_offscreen() {
        return Ok(());
    }
    if !access::is_allowed(false) {
        std::thread::spawn(|| access::is_allowed(true));
        return access::told();
    }
    // The user still holds the first keys for a moment, and this thread draws.
    std::thread::spawn(move || {
        if let Err(problem) = strike::press(&chord) {
            eprintln!("{problem}");
        }
    });
    Ok(())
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
    use navgator_core::config::check::deaf;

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

    /// `config check` has no Mac to ask, so it has names of its own.
    #[test]
    fn the_check_of_the_config_knows_the_same_keys() {
        let names = "space ` - = [ ] \\ ; ' , . / enter tab escape up down left right f1 f13 f24 \
                     a z 0 9 banana menu home pageup f99 left-cmd right-shift force-click mouse-4";
        for key in names.split_whitespace() {
            for text in [key.to_string(), format!("cmd+{key}"), format!("shift+{key}")] {
                let chord = text.parse::<Chord>().expect("a key");
                assert_eq!(Key::of(&chord).is_ok(), deaf(&text).is_none(), "{text}");
            }
        }
    }

    // spec: docs/specs/shortcuts.md#5
    #[test]
    fn a_plain_key_stays_with_the_other_apps() {
        assert!(hotkey("j").is_err());
        assert!(hotkey("f").is_err());
        assert!(hotkey("shift+j").is_err());
    }
}
