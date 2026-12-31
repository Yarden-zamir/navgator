//! A few words over all apps that go away by themselves, such as what a key
//! just did. A plugin says them with [`crate::plugin::News::popup`].

// spec: docs/specs/popup.md

use crate::{problem::Problem, theme::Color};
use serde::Deserialize;
use std::{collections::BTreeMap, fmt, sync::OnceLock, time::Duration};

/// So many stay side by side.
pub const MOST: usize = 4;

/// One thing to show. The same one again counts up.
#[derive(Clone, Default, PartialEq)]
pub struct Popup {
    /// Short signs before the text, each in a frame of its own.
    pub signs: Vec<String>,
    pub text: String,
    /// A quiet word about the popup itself. It stands alone.
    pub note: bool,
    /// How long it stays after the last one.
    pub stay: Duration,
    /// `glass-pill`, `neo-brutalist` or the id of a theme. Empty, and with a
    /// name that nobody knows, it has the look of the panel.
    pub look: String,
    /// Not in screenshots, recordings and a shared screen.
    pub unshared: bool,
}

/// It can hold what the user presses, so no log and no crash gets to see it.
impl fmt::Debug for Popup {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Popup")
    }
}

/// What a plugin wants from the popup.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Something can come at any moment, so be ready for it.
    Ready,
    Show(Popup),
    /// Nothing comes any more: take away all that is there for it.
    Done,
}

/// What is on the screen. Nothing else remembers it.
#[derive(Clone, Default, PartialEq)]
pub struct Board {
    /// The oldest first, each with how often it came.
    shown: Vec<(Popup, usize)>,
}

impl Board {
    pub fn add(&mut self, popup: Popup) {
        if popup.note || self.shown.iter().any(|(have, _)| have.note) {
            self.shown.clear();
        }
        let same = |have: &Popup| (&have.signs, &have.text) == (&popup.signs, &popup.text);
        match self.shown.last_mut() {
            Some((last, count)) if same(last) => (*last, *count) = (popup, *count + 1),
            _ => self.shown.push((popup, 1)),
        }
        let over = self.shown.len().saturating_sub(MOST);
        self.shown.drain(..over);
    }

    pub fn clear(&mut self) {
        self.shown.clear();
    }

    pub fn shown(&self) -> &[(Popup, usize)] {
        &self.shown
    }

    pub fn last(&self) -> Option<&Popup> {
        self.shown.last().map(|(popup, _)| popup)
    }
}

/// How a popup looks that has not the look of a theme.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skin {
    pub fill: Color,
    pub ink: Color,
    pub line: Color,
    pub cap: Color,
    pub cap_ink: Color,
    pub cap_line: Color,
    pub shadow: Color,
    pub edge: f32,
    pub radius: f32,
    pub cap_radius: f32,
    /// How far the shadow falls to the right and down.
    pub offset: f32,
    pub blur: f32,
    /// The text in capitals.
    pub upper: bool,
    pub weight: u16,
}

fn own() -> &'static BTreeMap<String, Skin> {
    static OWN: OnceLock<BTreeMap<String, Skin>> = OnceLock::new();
    OWN.get_or_init(|| read().expect("the built-in looks are valid"))
}

fn read() -> Result<BTreeMap<String, Skin>, Problem> {
    toml::from_str(include_str!("themes/popup.toml"))
        .map_err(|error| Problem::new("The looks of the popup have a mistake").because(error))
}

impl Skin {
    /// A look of its own by its name.
    pub fn named(name: &str) -> Option<Self> {
        own().get(name).cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn popup(text: &str) -> Popup {
        Popup { text: text.to_string(), ..Popup::default() }
    }

    fn on(board: &Board) -> String {
        let shown = board.shown().iter();
        shown.map(|(one, count)| format!("{}{count}", one.text)).collect::<Vec<_>>().join(" ")
    }

    // spec: docs/specs/popup.md#2
    #[test]
    fn the_same_counts_up_and_a_few_stay() {
        let mut board = Board::default();
        for text in ["tide", "tide", "ferry", "tide"] {
            board.add(popup(text));
        }
        assert_eq!(on(&board), "tide2 ferry1 tide1");
        for text in ["acorn", "lantern", "lantern"] {
            board.add(popup(text));
        }
        assert_eq!(on(&board), "ferry1 tide1 acorn1 lantern2");
        board.clear();
        assert!(board.last().is_none());
    }

    // spec: docs/specs/popup.md#3
    #[test]
    fn a_note_stands_alone() {
        let mut board = Board::default();
        board.add(popup("tide"));
        board.add(Popup { note: true, ..popup("moored") });
        assert_eq!(on(&board), "moored1");
        board.add(popup("ferry"));
        assert_eq!(on(&board), "ferry1");
    }

    // spec: docs/specs/popup.md#7
    #[test]
    fn what_it_says_is_in_no_log() {
        let secret = Popup { signs: vec!["reef".to_string()], ..popup("lantern") };
        let said = format!("{:?} {secret:#?}", Ask::Show(secret.clone()));
        assert_eq!(said, "Show(Popup) Popup");
    }

    // spec: docs/specs/popup.md#5
    #[test]
    fn each_look_is_easy_to_read() {
        for skin in own().values() {
            assert!(skin.ink.contrast(skin.fill) >= 4.5, "{skin:?}");
            assert!(skin.cap_ink.contrast(skin.cap) >= 4.5, "{skin:?}");
        }
        assert!(Skin::named("neo-brutalist").is_some() && Skin::named("glass-pill").is_some());
        assert!(Skin::named("quiet").is_none(), "that is a theme");
    }
}
