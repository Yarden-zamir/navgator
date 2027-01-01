//! What was pressed, how it shows, and of which sort it is.

use crate::{
    hear::{Heard, What, FN, HELD, MODIFIERS},
    layout::{Layout, Writes},
};
use navgator_core::command::{Chord, Mods};

const CTRL: u64 = 0x2001;
const ALT: u64 = 0x0060;
const SHIFT: u64 = 0x0006;
const CMD: u64 = 0x0018;
const CAPS_LOCK: u16 = 57;

/// In the order of the menus of macOS.
const KINDS: [(u64, &str); 5] = [(FN.1, "fn"), (CTRL, "⌃"), (ALT, "⌥"), (SHIFT, "⇧"), (CMD, "⌘")];

/// The keys that write nothing, or nothing that one sees: the place, the name
/// in the settings, and what shows.
const NAMED: &[(u16, &str, &str)] = &[
    (36, "enter", "Enter"),
    (48, "tab", "Tab"),
    (49, "space", "Space"),
    (51, "backspace", "Backspace"),
    (53, "escape", "Esc"),
    (71, "clear", "Clear"),
    (76, "enter", "Enter"),
    (114, "insert", "Insert"),
    (115, "home", "Home"),
    (116, "pageup", "Page up"),
    (117, "delete", "Delete"),
    (119, "end", "End"),
    (121, "pagedown", "Page down"),
    (123, "left", "←"),
    (124, "right", "→"),
    (125, "down", "↓"),
    (126, "up", "↑"),
];

/// The places of F1 to F20.
const FUNCTION: [u16; 20] =
    [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90];

/// The numbers that macOS has for the keys of sound, light and music.
const MEDIA: &[(u8, &str)] = &[
    (0, "Volume up"),
    (1, "Volume down"),
    (2, "Brightness up"),
    (3, "Brightness down"),
    (7, "Mute"),
    (16, "Play"),
    (17, "Next track"),
    (18, "Previous track"),
    (19, "Next track"),
    (20, "Previous track"),
    (21, "Key light up"),
    (22, "Key light down"),
];

/// The places of a keyboard of the US, until macOS told the layout.
const US: &str = "asdfhgzxcv\0bqweryt123465=97-80]ou[ip\0lj'k;\\,/nm.\0\0`";

/// What the user thinks of a key as. Each one is of one sort.
#[derive(Clone, Copy, PartialEq)]
pub enum Sort {
    /// With Command, Control or Option.
    Shortcut,
    /// It writes no sign.
    Special,
    /// Modifiers without a key.
    Alone,
    Media,
    Mouse,
    Letter,
    Capital,
    Sign,
}

/// It has no `Debug`, so that no log can have it.
pub struct Press {
    pub sort: Sort,
    pub signs: Vec<String>,
    pub text: String,
    /// What the recorder of the panel can call it.
    names: Vec<Chord>,
}

impl Press {
    fn new(sort: Sort, text: &str, held: u64) -> Self {
        let signs = KINDS.iter().filter(|(bits, _)| held & bits != 0);
        let signs = signs.map(|(_, sign)| sign.to_string()).collect();
        Self { sort, signs, text: text.to_string(), names: Vec::new() }
    }

    fn named(mut self, key: &str, held: u64) -> Self {
        let is = |bits: u64| held & bits != 0;
        let mods = Mods { cmd: is(CMD), ctrl: is(CTRL), alt: is(ALT), shift: is(SHIFT) };
        self.names.push(Chord { mods, key: key.to_lowercase() });
        self
    }

    /// Whether the user recorded this key in the settings.
    pub fn is_in(&self, chords: &[Chord]) -> bool {
        self.names.iter().any(|name| chords.contains(name))
    }
}

/// Knows which modifiers are down, and whether something came with them.
#[derive(Default)]
pub struct Hands {
    /// The key with the globe is down. The bit alone does not say it.
    globe: bool,
    /// All that were down together since the first one.
    together: u64,
    /// Another key or the mouse came, so they are no press of their own.
    used: bool,
}

impl Hands {
    pub fn hear(&mut self, heard: Heard, layout: Option<&Layout>) -> Option<Press> {
        if let What::Modifier { code } = heard.what {
            return self.modifier(code, heard.held);
        }
        self.used = true;
        let held = self.held(heard.held);
        match heard.what {
            What::Key { code } => Some(key(code, held, layout)),
            What::Media { key } => {
                let (_, text) = MEDIA.iter().find(|one| one.0 == key)?;
                Some(Press::new(Sort::Media, text, held))
            }
            What::Button(number @ 3..) => {
                Some(Press::new(Sort::Mouse, &format!("Mouse {number}"), held))
            }
            What::Button(_) | What::Scroll | What::Modifier { .. } => None,
        }
    }

    fn held(&self, bits: u64) -> u64 {
        let globe = if self.globe { FN.1 } else { 0 };
        (bits & HELD & !FN.1) | globe
    }

    fn modifier(&mut self, code: u16, bits: u64) -> Option<Press> {
        if code == CAPS_LOCK {
            // It says only that the light goes on or off.
            self.used = true;
            return Some(Press::new(Sort::Special, "Caps Lock", self.held(bits)));
        }
        if code == FN.0 {
            self.globe = bits & FN.1 != 0;
        }
        let held = self.held(bits);
        if held != 0 {
            if self.together == 0 {
                self.used = false;
            }
            self.together |= held;
            return None;
        }
        let together = std::mem::take(&mut self.together);
        (together != 0 && !self.used).then(|| tap(together))
    }
}

/// Modifiers that were pressed and let go without anything else.
fn tap(together: u64) -> Press {
    let one = MODIFIERS.iter().find(|one| one.2 == together);
    let is_right = one.is_some_and(|(name, ..)| name.starts_with("right-"));
    Press::new(Sort::Alone, if is_right { "right" } else { "" }, together)
}

fn key(code: u16, held: u64, layout: Option<&Layout>) -> Press {
    let command = held & (CMD | CTRL | ALT) != 0;
    let special = |name: &str, text: &str| {
        let sort = if command { Sort::Shortcut } else { Sort::Special };
        Press::new(sort, text, held).named(name, held)
    };
    if let Some((_, name, text)) = NAMED.iter().find(|one| one.0 == code) {
        return special(name, text);
    }
    if let Some(at) = FUNCTION.iter().position(|one| *one == code) {
        let name = format!("F{}", at + 1);
        return special(&name, &name);
    }
    let us = || {
        let sign = US.chars().nth(usize::from(code)).filter(|sign| *sign != '\0');
        Writes { plain: sign, cmd: sign, latin: sign, ..Writes::default() }
    };
    let writes = layout.and_then(|layout| layout.0.get(&code)).copied().unwrap_or_else(us);
    let is_ascii = |sign: &char| sign.is_ascii();
    let latin = writes.latin.or(writes.plain);
    let name = match (command, held & CMD != 0) {
        (_, true) => writes.cmd.filter(is_ascii).or(latin),
        (true, _) => writes.plain.filter(is_ascii).or(latin),
        _ => writes.plain.or(latin),
    };
    let Some(name) = name else {
        return special(&format!("key-{code}"), &format!("Key {code}"));
    };
    // What it writes, and not what the key is called: ! is a sign and no digit.
    let shifted = writes.shift.filter(|_| held & SHIFT != 0);
    let sign = shifted.or(writes.plain).unwrap_or(name);
    let sort = match sign {
        // With the globe, macOS opens something in place of a letter.
        _ if command || held & FN.1 != 0 => Sort::Shortcut,
        sign if sign.is_whitespace() => Sort::Special,
        sign if !sign.is_alphabetic() => Sort::Sign,
        _ if held & SHIFT != 0 => Sort::Capital,
        _ => Sort::Letter,
    };
    let text = name.to_lowercase().to_string();
    let press = Press::new(sort, &text.to_uppercase(), held).named(&text, held);
    match shifted {
        // The panel has the Latin letter of another alphabet.
        _ if sign.is_alphabetic() => press.named(&writes.cmd.unwrap_or(name).to_string(), held),
        // It takes Shift into the sign.
        Some(sign) => press.named(&sign.to_string(), held & !SHIFT),
        None => press,
    }
}
