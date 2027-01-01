//! Everything the user can tell the app to do, in one table. Buttons, menus,
//! the footer, the key hints and the `>` search all read it, so a control can
//! never show a wrong key.

// spec: docs/specs/keys.md

use crate::name::ActionName;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fmt, str::FromStr};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Mods {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

/// A key with its modifiers, written `cmd+shift+k`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Chord {
    pub mods: Mods,
    /// Lower case, as gpui names it: `a`, `enter`, `up`, `f1`, `,`.
    pub key: String,
}

impl FromStr for Chord {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let mut mods = Mods::default();
        let mut key = None;
        // `cmd++` is the plus key.
        let parts = match text.strip_suffix("++") {
            Some(rest) => rest.split('+').chain(["+"]).collect::<Vec<_>>(),
            None if text == "+" => vec!["+"],
            None => text.split('+').collect(),
        };
        for part in parts {
            match part.trim().to_ascii_lowercase().as_str() {
                "cmd" | "super" | "command" => mods.cmd = true,
                "ctrl" | "control" => mods.ctrl = true,
                "alt" | "opt" | "option" => mods.alt = true,
                "shift" => mods.shift = true,
                "" => return Err(format!("{text:?} has an empty part")),
                name if key.is_none() => {
                    let name = match name {
                        "esc" => "escape",
                        "return" => "enter",
                        name => name,
                    };
                    key = Some(name.to_string());
                }
                _ => return Err(format!("{text:?} has two keys")),
            }
        }
        let key = key.ok_or_else(|| format!("{text:?} has no key"))?;
        Ok(Self { mods, key })
    }
}

impl fmt::Display for Chord {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (held, name) in [
            (self.mods.cmd, "cmd"),
            (self.mods.ctrl, "ctrl"),
            (self.mods.alt, "alt"),
            (self.mods.shift, "shift"),
        ] {
            if held {
                write!(out, "{name}+")?;
            }
        }
        out.write_str(&self.key)
    }
}

/// The keys with a sign that can work in every app together with others.
const NAMED: [(&str, &str); 8] = [
    ("enter", "↵"),
    ("escape", "esc"),
    ("tab", "⇥"),
    ("space", "space"),
    ("up", "↑"),
    ("down", "↓"),
    ("left", "←"),
    ("right", "→"),
];
/// Those that work only in the app.
const INSIDE: [(&str, &str); 6] = [
    ("backspace", "⌫"),
    ("delete", "⌦"),
    ("pageup", "⇞"),
    ("pagedown", "⇟"),
    ("home", "↖"),
    ("end", "↘"),
];
/// Those that work in every app, and alone.
const ALONE: [(&str, &str); 12] = [
    ("force-click", "force click"),
    ("mouse-3", "mouse 3"),
    ("mouse-4", "mouse 4"),
    ("mouse-5", "mouse 5"),
    ("left-cmd", "left ⌘"),
    ("right-cmd", "right ⌘"),
    ("left-alt", "left ⌥"),
    ("right-alt", "right ⌥"),
    ("left-ctrl", "left ⌃"),
    ("right-ctrl", "right ⌃"),
    ("left-shift", "left ⇧"),
    ("right-shift", "right ⇧"),
];

impl Chord {
    /// Why this key cannot work in every app.
    pub fn deaf(&self) -> Option<&'static str> {
        let Self { key, mods } = self;
        let named = |all: &[(&str, &str)]| all.iter().any(|(name, _)| name == key);
        if named(&ALONE) {
            return (*mods != Mods::default()).then_some("it takes no other key with it");
        }
        let number = key.strip_prefix('f').and_then(|number| number.parse::<u8>().ok());
        let function = number.is_some_and(|number| (1..=24).contains(&number));
        let sign = |ch: char| ch.is_ascii_alphanumeric() || "`-=[]\\;',./".contains(ch);
        if !(function || named(&NAMED) || key.len() == 1 && key.chars().all(sign)) {
            return Some("it cannot be used in every app");
        }
        let alone = !(function || mods.cmd || mods.ctrl || mods.alt);
        alone.then_some("it needs cmd, ctrl or alt, or no other app gets the key")
    }

    /// The signs that macOS menus use: `⇧⌘K`.
    pub fn signs(&self) -> String {
        let mut signs = [
            (self.mods.ctrl, '⌃'),
            (self.mods.alt, '⌥'),
            (self.mods.shift, '⇧'),
            (self.mods.cmd, '⌘'),
        ]
        .into_iter()
        .filter_map(|(held, sign)| held.then_some(sign))
        .collect::<String>();
        let mut named = NAMED.iter().chain(&INSIDE).chain(&ALONE);
        match named.find(|(name, _)| *name == self.key) {
            Some((_, sign)) => signs.push_str(sign),
            None => signs.push_str(&self.key.to_uppercase()),
        }
        signs
    }
}

/// Where a key means something. The inner place wins over `Always`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Where {
    Always,
    List,
    Preview,
    Menu,
    Form,
    /// The settings page, which also takes the keys of a menu.
    Settings,
}

impl Where {
    /// A place above the panes. Its keys mean something only while it is open,
    /// so they take nothing away from the keys of the panes.
    pub fn is_above(self) -> bool {
        matches!(self, Self::Menu | Self::Form | Self::Settings)
    }
}

macro_rules! commands {
    ($($name:ident $id:literal $title:literal $icon:literal $place:ident [$($key:literal),*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Command { $($name),* }

        impl Command {
            pub const ALL: &'static [Self] = &[$(Self::$name),*];

            /// The name in the config.
            pub fn id(self) -> &'static str { match self { $(Self::$name => $id),* } }
            pub fn title(self) -> &'static str { match self { $(Self::$name => $title),* } }
            pub fn icon(self) -> &'static str { match self { $(Self::$name => $icon),* } }
            pub fn place(self) -> Where { match self { $(Self::$name => Where::$place),* } }
            fn keys(self) -> &'static [&'static str] { match self { $(Self::$name => &[$($key),*]),* } }
        }
    };
}

commands! {
    Open "open" "Open" "\u{f08e}" List ["enter"];
    Actions "actions" "Actions" "\u{f0e7}" Always ["cmd+k", "ctrl+enter"];
    Create "create" "New" "\u{f067}" Always ["cmd+n", "ctrl+n"];
    Copy "copy" "Copy this" "\u{f0c5}" Always ["cmd+c"];
    CopyPath "copy-path" "Copy path" "\u{f0c5}" Always ["cmd+shift+c"];
    OpenPage "open-page" "Open page in the browser" "\u{f09b}" Always ["cmd+o"];
    EditTags "edit-tags" "Edit tags" "\u{f02b}" Always ["ctrl+t"];
    EditNote "edit-note" "Edit note" "\u{f249}" Always ["cmd+shift+n"];
    Rename "rename" "Change the name shown" "\u{f246}" List ["f2"];
    Hide "hide" "Hide from the list" "\u{f070}" Always [];
    TakeAway "take-away" "Take this away" "\u{f1f8}" List ["cmd+shift+backspace"];
    Up "up" "Up" "\u{f062}" List ["up"];
    Down "down" "Down" "\u{f063}" List ["down"];
    Fold "fold" "Fold, or go to the parent" "\u{f104}" List ["left"];
    LookInside "look-inside" "Unfold, or go into the preview" "\u{f105}" List ["right"];
    SelectUp "select-up" "Select the one above too" "\u{f062}" List ["shift+up"];
    SelectDown "select-down" "Select the one below too" "\u{f063}" List ["shift+down"];
    PreviousSibling "previous-sibling" "Previous on this level" "\u{f102}" List ["alt+up"];
    NextSibling "next-sibling" "Next on this level" "\u{f103}" List ["alt+down"];
    FoldAll "fold-all" "Fold everything" "\u{f066}" List ["cmd+shift+left"];
    UnfoldAll "unfold-all" "Unfold everything" "\u{f065}" List ["cmd+shift+right"];
    StepInside "step-inside" "Step inside" "\u{f090}" Always ["alt+right"];
    StepOut "step-out" "Step out again" "\u{f08b}" Always ["alt+left"];
    PageUp "page-up" "Page up" "\u{f102}" List ["pageup"];
    PageDown "page-down" "Page down" "\u{f103}" List ["pagedown"];
    First "first" "First" "\u{f102}" List ["cmd+up", "home"];
    Last "last" "Last" "\u{f103}" List ["cmd+down", "end"];
    NextPane "next-pane" "Next pane" "\u{f061}" Always ["tab"];
    PreviousPane "previous-pane" "Previous pane" "\u{f060}" Always ["shift+tab"];
    FocusList "focus-list" "Go to the list" "\u{f03a}" Always ["cmd+1", "cmd+f", "cmd+l"];
    FocusPreview "focus-preview" "Go to the preview" "\u{f06e}" Always ["cmd+2"];
    NextTab "next-tab" "Next preview" "\u{f061}" Always ["cmd+shift+]", "ctrl+tab"];
    PreviousTab "previous-tab" "Previous preview" "\u{f060}" Always ["cmd+shift+[", "ctrl+shift+tab"];
    Tab1 "tab-1" "Preview 1" "\u{f06e}" Always ["alt+1"];
    Tab2 "tab-2" "Preview 2" "\u{f06e}" Always ["alt+2"];
    Tab3 "tab-3" "Preview 3" "\u{f06e}" Always ["alt+3"];
    Tab4 "tab-4" "Preview 4" "\u{f06e}" Always ["alt+4"];
    Tab5 "tab-5" "Preview 5" "\u{f06e}" Always ["alt+5"];
    Tab6 "tab-6" "Preview 6" "\u{f06e}" Always ["alt+6"];
    Tab7 "tab-7" "Preview 7" "\u{f06e}" Always ["alt+7"];
    Tab8 "tab-8" "Preview 8" "\u{f06e}" Always ["alt+8"];
    Tab9 "tab-9" "Preview 9" "\u{f06e}" Always ["alt+9"];
    Pin "pin-preview" "Keep this preview in sight" "\u{f08d}" Always ["cmd+d"];
    WidePreview "wide-preview" "Widen the preview" "\u{f065}" Always ["cmd+shift+enter"];
    ReloadPreview "reload-preview" "Reload this preview" "\u{f021}" Preview ["cmd+shift+r"];
    AddPreview "add-preview" "Add and arrange previews" "\u{f067}" Always ["cmd+p"];
    ContextMenu "context-menu" "Menu for this" "\u{f0c9}" Always ["shift+f10"];
    ForgetSites "forget-sites" "Clear website data" "\u{f1f8}" Always [];
    Sort "sort" "Sort" "\u{f0dc}" Always ["cmd+s"];
    Group "group" "Group by folder" "\u{f07c}" Always ["cmd+g"];
    Commands "commands" "Search commands and settings" "\u{f120}" Always ["cmd+shift+p"];
    Themes "themes" "Themes" "\u{f1fc}" Always ["cmd+t"];
    Settings "settings" "Settings" "\u{f013}" Always ["cmd+,"];
    OpenConfig "open-config" "Open the config file" "\u{f0f6}" Always ["cmd+shift+,"];
    Sources "sources" "Add a source" "\u{f1c0}" Always [];
    Keys "keys" "Keys" "\u{f11c}" Always ["f1", "cmd+/"];
    Bigger "bigger" "Bigger" "\u{f00e}" Always ["cmd+=", "cmd++"];
    Smaller "smaller" "Smaller" "\u{f010}" Always ["cmd+-"];
    NormalSize "normal-size" "Normal size" "\u{f002}" Always ["cmd+0"];
    Density "density" "Row height" "\u{f0c9}" Always [];
    Presets "presets" "Choose what this is for" "\u{f0ca}" Always [];
    FreshConfig "fresh-config" "Start with a new config" "\u{f15b}" Always [];
    Refresh "refresh" "Look again" "\u{f021}" Always ["cmd+r"];
    Back "back" "Back" "\u{f060}" Always ["escape"];
    Leave "leave" "Hide the panel" "\u{f00d}" Always ["cmd+w"];
    Confirm "confirm" "Do it" "\u{f00c}" Form ["enter"];
    Accept "accept" "Take the suggestion" "\u{f054}" Form ["tab"];
    RemoveEntry "remove-entry" "Remove this entry" "\u{f1f8}" Form ["cmd+shift+backspace"];
    Discard "discard" "Discard the changes" "\u{f0e2}" Form ["cmd+alt+z"];
    MenuUp "menu-up" "Up" "\u{f062}" Menu ["up"];
    MenuDown "menu-down" "Down" "\u{f063}" Menu ["down"];
    MenuPick "menu-pick" "Choose" "\u{f00c}" Menu ["enter"];
    Press "press" "Switch or press this" "\u{f046}" Menu ["space"];
    Undo "undo" "Undo the last change" "\u{f0e2}" Settings ["cmd+z"];
    Redo "redo" "Do it again" "\u{f01e}" Settings ["cmd+shift+z"];
    Less "less" "The value before" "\u{f060}" Settings ["left"];
    More "more" "The next value" "\u{f061}" Settings ["right"];
    Remove "remove" "Remove this" "\u{f1f8}" Settings ["cmd+backspace"];
    Reset "reset" "Back to the default" "\u{f0e2}" Settings ["cmd+shift+backspace"];
    MoveUp "move-up" "Move up" "\u{f062}" Settings ["alt+up"];
    MoveDown "move-down" "Move down" "\u{f063}" Settings ["alt+down"];
    OpenInFile "open-in-file" "Open in its file" "\u{f0f6}" Menu ["cmd+o"];
    EditEntry "edit-entry" "Edit this entry" "\u{f044}" Menu ["cmd+e"];
}

impl Command {
    pub fn named(id: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|command| command.id() == id)
    }

    /// One for each preview that the user sees, from the first on.
    pub const TABS: [Self; 9] = [
        Self::Tab1,
        Self::Tab2,
        Self::Tab3,
        Self::Tab4,
        Self::Tab5,
        Self::Tab6,
        Self::Tab7,
        Self::Tab8,
        Self::Tab9,
    ];
}

/// What a key or a shortcut does: a command, an action, or nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Bound {
    Command(Command),
    Action(ActionName),
    Off,
}

/// The words of the config. A command wins over an action with its id.
impl From<&str> for Bound {
    fn from(text: &str) -> Self {
        let id = text.strip_prefix("app:").unwrap_or(text);
        match Command::named(id) {
            Some(command) => Self::Command(command),
            None if text == "off" => Self::Off,
            None => Self::Action(text.into()),
        }
    }
}

impl fmt::Display for Bound {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Command(command) => command.id(),
            Self::Action(name) => name.as_str(),
            Self::Off => "off",
        })
    }
}

impl Bound {
    /// Where a key of it counts.
    pub fn place(&self) -> Where {
        match self {
            Self::Command(command) => command.place(),
            Self::Action(_) | Self::Off => Where::Always,
        }
    }

    /// A key with this does this action, when it is offered.
    pub fn fits(&self, plugin: &str, id: &str) -> bool {
        matches!(self, Self::Action(name) if name.fits(plugin, id))
    }
}

#[derive(Clone, Debug)]
pub struct Keymap {
    bound: BTreeMap<(Where, Chord), Bound>,
}

impl Default for Keymap {
    fn default() -> Self {
        let all = Command::ALL.iter().flat_map(|command| {
            let place = move |chord| ((command.place(), chord), Bound::Command(*command));
            Self::built_in(*command).into_iter().map(place)
        });
        Self { bound: all.collect() }
    }
}

impl Keymap {
    /// The built-in keys with the `[keys]` of the config on top:
    /// `"cmd+j" = "actions"`, `"cmd+t" = "off"`, or `"cmd+1" = "open-t3"` and
    /// `"cmd+2" = "git:fetch"` for an action.
    pub fn with(keys: &BTreeMap<String, String>) -> Result<Self, String> {
        let mut keymap = Self::default();
        for (key, name) in keys {
            let chord = key.parse::<Chord>().map_err(|error| format!("keys.{key:?}: {error}"))?;
            let bound = Bound::from(name.as_str());
            // A key of the panes has one meaning, wherever it had others before.
            // Menus and forms keep theirs, or Enter for an action would leave
            // no way to choose in a menu.
            let place = bound.place();
            if place == Where::Always {
                keymap.bound.retain(|(at, have), _| at.is_above() || *have != chord);
            }
            keymap.bound.insert((place, chord), bound);
        }
        Ok(keymap)
    }

    pub fn find(&self, place: Where, chord: &Chord) -> Option<&Bound> {
        self.at(&[place, Where::Always], chord)
    }

    /// What the key does where these places count, the inner one first.
    pub fn at(&self, places: &[Where], chord: &Chord) -> Option<&Bound> {
        places.iter().find_map(|place| self.bound.get(&(*place, chord.clone())))
    }

    /// The keys of a command, the shortest first.
    pub fn chords(&self, wanted: &Bound) -> Vec<&Chord> {
        self.chords_that(|bound| bound == wanted)
    }

    /// The keys that do it, the shortest first.
    pub fn chords_that(&self, does: impl Fn(&Bound) -> bool) -> Vec<&Chord> {
        let chords = self.all().filter(|(_, _, bound)| does(bound));
        let mut chords = chords.map(|(_, chord, _)| chord).collect::<Vec<_>>();
        let weight = |Chord { mods, .. }: &Chord| {
            [mods.cmd, mods.ctrl, mods.alt, mods.shift].into_iter().filter(|held| *held).count()
        };
        // Cmd is the key that people on a Mac expect.
        chords.sort_by_key(|chord| (weight(chord), !chord.mods.cmd, chord.key.len()));
        chords
    }

    pub fn chord(&self, command: Command) -> Option<&Chord> {
        self.chords(&Bound::Command(command)).into_iter().next()
    }

    /// The built-in keys of a command.
    pub fn built_in(command: Command) -> Vec<Chord> {
        let keys = command.keys().iter();
        keys.map(|key| key.parse().expect("a built-in key is valid")).collect()
    }

    pub fn all(&self) -> impl Iterator<Item = (Where, &Chord, &Bound)> {
        self.bound.iter().map(|((place, chord), bound)| (*place, chord, bound))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_read_and_show() {
        for (text, back, signs) in [
            ("cmd+shift+k", "cmd+shift+k", "⇧⌘K"),
            ("Option+Up", "alt+up", "⌥↑"),
            ("cmd++", "cmd++", "⌘+"),
            ("esc", "escape", "esc"),
            ("+", "+", "+"),
        ] {
            let chord = text.parse::<Chord>().expect(text);
            assert_eq!(chord.to_string(), back);
            assert_eq!(chord.signs(), signs);
        }
        for bad in ["", "cmd", "a+b", "cmd+"] {
            assert!(bad.parse::<Chord>().is_err(), "{bad}");
        }
    }

    // spec: docs/specs/keys.md#2
    #[test]
    fn no_two_commands_share_a_key_in_one_place() {
        let mut count = 0;
        for command in Command::ALL {
            count += command.keys().len();
        }
        assert_eq!(Keymap::default().bound.len(), count);
    }

    // spec: docs/specs/keys.md#1
    #[test]
    fn the_config_changes_keys() {
        let keys = [("cmd+j", "actions"), ("cmd+t", "off"), ("enter", "open-t3")];
        let keys = keys.map(|(key, name)| (key.to_string(), name.to_string())).into();
        let keymap = Keymap::with(&keys).expect("valid keys");
        let find = |key: &str| {
            let chord = key.parse().expect("a key");
            keymap.find(Where::List, &chord).cloned()
        };
        assert_eq!(find("cmd+j"), Some(Bound::Command(Command::Actions)));
        assert_eq!(find("cmd+k"), Some(Bound::Command(Command::Actions)));
        assert_eq!(find("cmd+t"), Some(Bound::Off));
        assert_eq!(find("enter"), Some(Bound::Action("open-t3".into())));
        let enter = "enter".parse().expect("a key");
        assert_eq!(
            keymap.find(Where::Menu, &enter),
            Some(&Bound::Command(Command::MenuPick)),
            "a menu still works"
        );
        assert_eq!(keymap.chord(Command::Themes), None);
        let shown = keymap.chord(Command::Actions).map(Chord::to_string);
        assert!(shown.is_some_and(|key| key.starts_with("cmd+")));
    }
}
