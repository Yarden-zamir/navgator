//! What was pressed, as an item that the rules can ask about.

use crate::{
    hear::{Board, Heard, What, FN, HELD, MODIFIERS},
    layout::{Layout, Writes},
};
use navgator_core::item::{Item, ItemId};

const CTRL: u64 = 0x2001;
const ALT: u64 = 0x0060;
const SHIFT: u64 = 0x0006;
const CMD: u64 = 0x0018;
const CAPS_LOCK: u16 = 57;

/// In the order of the menus of macOS.
const KINDS: [(u64, &str, &str); 5] = [
    (FN.1, "fn", "fn"),
    (CTRL, "ctrl", "⌃"),
    (ALT, "alt", "⌥"),
    (SHIFT, "shift", "⇧"),
    (CMD, "cmd", "⌘"),
];

/// The keys that write nothing, or nothing that one sees: the place, the name
/// for the rules, and what shows.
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
    (116, "page-up", "Page up"),
    (117, "delete", "Delete"),
    (119, "end", "End"),
    (121, "page-down", "Page down"),
    (123, "left", "←"),
    (124, "right", "→"),
    (125, "down", "↓"),
    (126, "up", "↑"),
];

/// The places of F1 to F20.
const FUNCTION: [u16; 20] =
    [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90];

/// The numbers that macOS has for the keys of sound, light and music.
const MEDIA: &[(u8, &str, &str)] = &[
    (0, "volume-up", "Volume up"),
    (1, "volume-down", "Volume down"),
    (2, "brightness-up", "Brightness up"),
    (3, "brightness-down", "Brightness down"),
    (7, "mute", "Mute"),
    (16, "play", "Play"),
    (17, "next", "Next track"),
    (18, "previous", "Previous track"),
    (19, "next", "Next track"),
    (20, "previous", "Previous track"),
    (21, "light-up", "Key light up"),
    (22, "light-down", "Key light down"),
];

/// The places of a keyboard of the US, until macOS told the layout.
const US: &str = "asdfhgzxcv\0bqweryt123465=97-80]ou[ip\0lj'k;\\,/nm.\0\0`";

/// It has no `Debug`, so that no log can have it.
pub struct Press {
    pub item: Item,
    pub signs: Vec<String>,
    pub text: String,
}

impl Press {
    fn new(name: &str, text: &str, held: u64) -> Self {
        let mut item = Item::new(ItemId::new("key"), "key", name);
        item.facts.insert("key".to_string(), name.to_string());
        let kinds = KINDS.iter().filter(|(bits, ..)| held & bits != 0);
        let mut signs = Vec::new();
        for (_, flag, sign) in kinds {
            item.flags.insert((*flag).to_string());
            signs.push((*sign).to_string());
        }
        let plain = held & !SHIFT == 0;
        item.flags.extend(plain.then(|| "plain".to_string()));
        item.flags.extend((held == 0).then(|| "alone".to_string()));
        Self { item, signs, text: text.to_string() }
    }

    fn is(mut self, flag: &str, yes: bool) -> Self {
        self.item.flags.extend(yes.then(|| flag.to_string()));
        self
    }

    pub fn app(&mut self, name: Option<String>) {
        self.item.facts.extend(name.map(|name| ("app".to_string(), name)));
    }

    pub fn board(&mut self, board: Option<Board>) {
        let Some(board) = board else { return };
        let kind = if board.built_in { "built-in" } else { "external" };
        self.item.flags.insert(kind.to_string());
        self.item.facts.insert("keyboard".to_string(), board.name);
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
            What::Key { code, again } => Some(key(code, held, layout).is("repeat", again)),
            What::Media { key, again } => {
                let (_, name, text) = MEDIA.iter().find(|one| one.0 == key)?;
                Some(Press::new(name, text, held).is("media", true).is("repeat", again))
            }
            What::Button(number @ 3..) => {
                let (name, text) = (format!("mouse-{number}"), format!("Mouse {number}"));
                Some(Press::new(&name, &text, held).is("mouse", true))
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
            return Some(Press::new("caps-lock", "Caps Lock", self.held(bits)));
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
    let mut press = Press::new("", "", together).is("tap", true);
    let one = MODIFIERS.iter().find(|one| one.2 == together);
    let name = match one {
        Some((name, ..)) => (*name).to_string(),
        None => {
            let kinds = KINDS.iter().filter(|(bits, ..)| together & bits != 0);
            kinds.map(|(_, name, _)| *name).collect::<Vec<_>>().join("+")
        }
    };
    if name.starts_with("right-") {
        press.text = "right".to_string();
    }
    press.item.facts.insert("key".to_string(), name.clone());
    press.item.name = name;
    press
}

fn key(code: u16, held: u64, layout: Option<&Layout>) -> Press {
    if let Some((_, name, text)) = NAMED.iter().find(|one| one.0 == code) {
        return Press::new(name, text, held);
    }
    if let Some(at) = FUNCTION.iter().position(|one| *one == code) {
        let number = at + 1;
        return Press::new(&format!("f{number}"), &format!("F{number}"), held).is("function", true);
    }
    let us = || {
        let sign = US.chars().nth(usize::from(code)).filter(|sign| *sign != '\0');
        Writes { plain: sign, cmd: sign, latin: sign, ..Writes::default() }
    };
    let writes = layout.and_then(|layout| layout.0.get(&code)).copied().unwrap_or_else(us);
    let is_ascii = |sign: &char| sign.is_ascii();
    let latin = writes.latin.or(writes.plain);
    let command = held & (CMD | CTRL | ALT) != 0;
    let name = match (command, held & CMD != 0) {
        (_, true) => writes.cmd.filter(is_ascii).or(latin),
        (true, _) => writes.plain.filter(is_ascii).or(latin),
        _ => writes.plain.or(latin),
    };
    let Some(name) = name else {
        return Press::new(&format!("key-{code}"), &format!("Key {code}"), held);
    };
    // What it writes, and not what the key is called: ! is a sign and no digit.
    let shifted = writes.shift.filter(|_| held & SHIFT != 0);
    let sign = shifted.or(writes.plain).unwrap_or(name);
    let (letter, digit) = (sign.is_alphabetic(), sign.is_numeric());
    let name = name.to_lowercase().to_string();
    Press::new(&name, &name.to_uppercase(), held)
        .is("letter", letter)
        .is("digit", digit)
        .is("punctuation", !letter && !digit && !sign.is_whitespace())
}
