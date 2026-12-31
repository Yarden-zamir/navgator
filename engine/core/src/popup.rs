//! A few words over all apps that go away by themselves, such as what a key
//! just did. A plugin says them with [`crate::plugin::Base::popup`].

// spec: docs/specs/popup.md

use crate::{problem::Problem, theme::Color};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{fmt, ops::RangeInclusive, sync::OnceLock, time::Duration};

/// So far from the lower edge, there is room for the small popup that a Dock
/// tool has above the Dock.
const ABOVE_THE_DOCK: f32 = 84.;
/// And for a Dock that comes and goes.
const FOR_A_HIDDEN_DOCK: f32 = 160.;
const FROM_AN_EDGE: f32 = 24.;

const TIME: RangeInclusive<u32> = 50..=60_000;
const SIZE: RangeInclusive<u32> = 50..=400;
const OFFSET: RangeInclusive<u32> = 0..=2_000;
const MOST: RangeInclusive<u32> = 1..=12;

/// A look of its own, beside those of the themes. dockctl has the same names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Named {
    /// A dark pill with a blue glow.
    GlassPill,
    /// Yellow and black, with a hard shadow.
    NeoBrutalist,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    #[default]
    Bottom,
    BottomRight,
}

/// A side, or the middle between two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Start,
    Middle,
    End,
}

impl Place {
    /// From left to right, and from top to bottom.
    pub fn sides(self) -> (Side, Side) {
        use Side::{End, Middle, Start};
        match self {
            Self::TopLeft => (Start, Start),
            Self::Top => (Middle, Start),
            Self::TopRight => (End, Start),
            Self::Left => (Start, Middle),
            Self::Center => (Middle, Middle),
            Self::Right => (End, Middle),
            Self::BottomLeft => (Start, End),
            Self::Bottom => (Middle, End),
            Self::BottomRight => (End, End),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Screen {
    /// The one with the active window.
    #[default]
    Keyboard,
    /// The one with the mouse pointer.
    Pointer,
    /// The one with the menu bar in the display settings.
    Main,
    All,
}

/// What becomes of the same one again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Repeats {
    /// One with a number, such as ×3.
    #[default]
    Count,
    /// One, without a number.
    Once,
    /// Each one by itself.
    Each,
}

/// The keys of a [`Style`] in the order of the form, and those that people rarely
/// change.
const FIRST: [&str; 8] =
    ["place", "size", "offset", "theme", "duration", "most", "stack", "repeats"];
const LAST: [&str; 3] = ["screen", "fade", "unshared"];

/// How and where a popup shows. The host puts these keys into the settings of
/// each plugin with [`crate::plugin::Info::popup`], and reads them.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(default)]
pub struct Style {
    /// One of nine places on the screen, clear of the menu bar, the notch and the Dock (NSScreen.visibleFrame).
    #[schemars(title = "Place")]
    pub place: Place,
    /// Of everything in it, in percent, from 50 to 400. 100 is a text of 19 pt.
    #[schemars(title = "Size (%)")]
    pub size: u32,
    /// From the edges that it is at, from 0 to 2000 pt. What would leave the screen stops at its edge. Without it: 84 pt above the Dock, so that the popup of dockctl has room, else 24 pt.
    #[schemars(title = "Distance from the edge (pt)")]
    pub offset: Option<u32>,
    /// How long all of them stay after the last one, from 50 to 60000 ms.
    #[schemars(title = "Time (ms)")]
    pub duration: u32,
    /// The names and colors are those of dockctl. Not set: the theme of the panel (look.theme).
    #[schemars(title = "Look")]
    pub theme: Option<Named>,
    /// The last ones that stay, from 1 to 12. What does not fit on the screen goes first.
    #[schemars(title = "How many at once")]
    pub most: u32,
    /// Below each other in place of side by side. The newest is next to the edge.
    #[schemars(title = "As a stack")]
    pub stack: bool,
    /// The same one again, also while a key is held (autorepeat).
    #[schemars(title = "Repeats")]
    pub repeats: Repeats,
    /// Where it shows (NSScreen).
    #[schemars(title = "Screen")]
    pub screen: Screen,
    /// Fades out in 140 ms. Not with Reduce motion.
    #[schemars(title = "Fade out")]
    pub fade: bool,
    /// Asks macOS to leave it out of screenshots and a shared screen. Programs that record with ScreenCaptureKit can still show it.
    #[schemars(title = "Hide from screen sharing (NSWindow.sharingType)")]
    pub unshared: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            place: Place::default(),
            size: 100,
            offset: None,
            duration: 1500,
            theme: None,
            most: 4,
            stack: false,
            repeats: Repeats::default(),
            screen: Screen::default(),
            fade: false,
            unshared: false,
        }
    }
}

impl Style {
    /// What `[plugins.<id>]` says about the popup, and what is left for the plugin
    /// itself. `schema` has all keys that can be there.
    pub(crate) fn read(id: &str, all: &Value, schema: &Value) -> Result<(Self, Value), Problem> {
        let bad = |why: String| Problem::new(format!("[plugins.{id}] is wrong")).because(why);
        let Some(keys) = all.as_object() else {
            return Ok((Self::default(), all.clone()));
        };
        if let Some(unknown) = keys.keys().find(|key| schema["properties"].get(key).is_none()) {
            return Err(bad(format!("There is no setting {unknown:?}")));
        }
        let ours = |(key, _): &(String, Value)| FIRST.iter().chain(&LAST).any(|own| own == key);
        let (style, rest) = keys.clone().into_iter().partition::<Map<_, _>, _>(ours);
        let style = serde_json::from_value::<Self>(Value::Object(style));
        let style = style.map_err(|error| bad(error.to_string()))?;
        style.check().map_err(bad)?;
        Ok((style, Value::Object(rest)))
    }

    /// What is out of its limits, in words.
    fn check(&self) -> Result<(), String> {
        let offset = self.offset.unwrap_or(*OFFSET.start());
        let all = [
            ("duration", self.duration, TIME),
            ("size", self.size, SIZE),
            ("offset", offset, OFFSET),
            ("most", self.most, MOST),
        ];
        for (name, value, limits) in all {
            if !limits.contains(&value) {
                let (least, most) = (limits.start(), limits.end());
                return Err(format!("{name} is {value}, and can be from {least} to {most}"));
            }
        }
        Ok(())
    }

    /// The schema of a plugin with the keys of its popup. The first one of the
    /// plugin, which turns it on, stays the first.
    pub(crate) fn join(mut schema: Value) -> Value {
        let mut own = json!(schemars::schema_for!(Self));
        // How far one step of a number goes.
        for (name, step, limits) in
            [("duration", 250, TIME), ("size", 25, SIZE), ("offset", 10, OFFSET), ("most", 1, MOST)]
        {
            let field = &mut own["properties"][name];
            field["step"] = json!(step);
            field["minimum"] = json!(limits.start());
            field["maximum"] = json!(limits.end());
        }
        own["properties"]["place"]["columns"] = json!(3);
        for part in ["properties", "definitions"] {
            for (name, about) in own[part].as_object().cloned().unwrap_or_default() {
                schema[part][name] = about;
            }
        }
        let mut order = schema["order"].as_array().cloned().unwrap_or_default();
        let at = order.len().min(1);
        order.splice(at..at, FIRST.map(Value::from));
        order.extend(LAST.map(Value::from));
        schema["order"] = Value::Array(order);
        schema
    }

    pub fn stay(&self) -> Duration {
        Duration::from_millis(u64::from(self.duration))
    }

    pub fn scale(&self) -> f32 {
        self.size as f32 / 100.
    }

    /// How far it is from the sides and from the top or bottom, in points.
    /// `dock` is what the Dock takes of the lower edge now.
    pub fn offsets(&self, dock: f32) -> (f32, f32) {
        if let Some(offset) = self.offset {
            return (offset as f32, offset as f32);
        }
        let high = match self.place.sides().1 {
            Side::End => ABOVE_THE_DOCK.max(FOR_A_HIDDEN_DOCK - dock),
            _ => FROM_AN_EDGE,
        };
        (FROM_AN_EDGE, high)
    }
}

/// One thing to show.
#[derive(Clone, Default, PartialEq)]
pub struct Popup {
    /// Short signs before the text, each in a frame of its own.
    pub signs: Vec<String>,
    pub text: String,
    /// A quiet word about the popup itself. It stands alone.
    pub note: bool,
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
    /// These in place of all that is there, for a user who changes the settings.
    Sample(Vec<Popup>),
}

/// What is on the screen. Nothing else remembers it.
#[derive(Clone, Default, PartialEq)]
pub struct Board {
    /// The oldest first, each with how often it came.
    shown: Vec<(Popup, usize)>,
    /// That of the last one is for all that are there.
    style: Style,
}

impl Board {
    /// No more than `fit` have room.
    pub fn add(&mut self, popup: Popup, style: &Style, fit: usize) {
        self.style.clone_from(style);
        if popup.note || self.shown.iter().any(|(have, _)| have.note) {
            self.shown.clear();
        }
        let repeats = style.repeats;
        let same = |have: &Popup| (&have.signs, &have.text) == (&popup.signs, &popup.text);
        let most = (style.most as usize).min(fit).max(1);
        match self.shown.last_mut() {
            Some((last, count)) if repeats != Repeats::Each && same(last) => {
                let more = usize::from(repeats == Repeats::Count);
                (*last, *count) = (popup, *count + more);
            }
            _ => self.shown.push((popup, 1)),
        }
        let over = self.shown.len().saturating_sub(most);
        self.shown.drain(..over);
    }

    pub fn clear(&mut self) {
        self.shown.clear();
    }

    pub fn shown(&self) -> &[(Popup, usize)] {
        &self.shown
    }

    /// How all of them look. `None` when there is nothing to see.
    pub fn style(&self) -> Option<&Style> {
        (!self.shown.is_empty()).then_some(&self.style)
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

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Skins {
    glass_pill: Skin,
    neo_brutalist: Skin,
}

fn own() -> &'static Skins {
    static OWN: OnceLock<Skins> = OnceLock::new();
    OWN.get_or_init(|| read().expect("the built-in looks are valid"))
}

fn read() -> Result<Skins, Problem> {
    toml::from_str(include_str!("themes/popup.toml"))
        .map_err(|error| Problem::new("The looks of the popup have a mistake").because(error))
}

impl Skin {
    pub fn of(name: Named) -> &'static Self {
        match name {
            Named::GlassPill => &own().glass_pill,
            Named::NeoBrutalist => &own().neo_brutalist,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn popup(text: &str) -> Popup {
        Popup { text: text.to_string(), ..Popup::default() }
    }

    /// What is left of these words.
    fn on(style: &Style, fit: usize, words: &str) -> String {
        let mut board = Board::default();
        for text in words.split(' ') {
            board.add(popup(text), style, fit);
        }
        let shown = board.shown().iter();
        shown.map(|(one, count)| format!("{}{count}", one.text)).collect::<Vec<_>>().join(" ")
    }

    // spec: docs/specs/popup.md#2,11,13
    #[test]
    fn the_last_ones_stay_and_repeats_are_as_the_user_wants() {
        let words = "ferry tide tide acorn reef lantern lantern";
        let with = |most, repeats| Style { most, repeats, ..Style::default() };
        let same = Style::default();
        assert_eq!(on(&same, 9, words), "tide2 acorn1 reef1 lantern2");
        assert_eq!(on(&with(2, Repeats::Once), 9, words), "reef1 lantern1");
        assert_eq!(on(&with(3, Repeats::Each), 9, words), "reef1 lantern1 lantern1");
        assert_eq!(on(&with(12, Repeats::Count), 2, words), "reef1 lantern2", "no more fit");
        assert_eq!(on(&with(12, Repeats::Count), 0, words), "lantern2", "one always shows");
    }

    // spec: docs/specs/popup.md#3
    #[test]
    fn a_note_stands_alone() {
        let (mut board, style) = (Board::default(), Style::default());
        let shown = |board: &Board| match board.shown() {
            [(one, _)] => one.text.clone(),
            all => panic!("one, and not {}", all.len()),
        };
        board.add(popup("tide"), &style, 9);
        board.add(Popup { note: true, ..popup("moored") }, &style, 9);
        assert_eq!(shown(&board), "moored");
        board.add(popup("ferry"), &style, 9);
        assert_eq!(shown(&board), "ferry");
        board.clear();
        assert!(board.style().is_none());
    }

    // spec: docs/specs/popup.md#7
    #[test]
    fn what_it_says_is_in_no_log() {
        let secret = Popup { signs: vec!["reef".to_string()], ..popup("lantern") };
        let said = format!("{:?} {secret:#?}", Ask::Sample(vec![secret.clone()]));
        assert_eq!(said, "Sample([Popup]) Popup");
    }

    // spec: docs/specs/popup.md#5
    #[test]
    fn each_look_is_easy_to_read() {
        for skin in [Named::GlassPill, Named::NeoBrutalist].map(Skin::of) {
            assert!(skin.ink.contrast(skin.fill) >= 4.5, "{skin:?}");
            assert!(skin.cap_ink.contrast(skin.cap) >= 4.5, "{skin:?}");
        }
    }

    // spec: docs/specs/popup.md#12
    #[test]
    fn a_number_out_of_its_limits_is_named() {
        assert_eq!(Style::default().check(), Ok(()));
        for (name, style) in [
            ("size", json!({ "size": 401 })),
            ("size", json!({ "size": 49 })),
            ("most", json!({ "most": 0 })),
            ("offset", json!({ "offset": 2001 })),
            ("duration", json!({ "duration": 5 })),
        ] {
            let style = serde_json::from_value::<Style>(style).expect("numbers");
            assert!(style.check().expect_err("too much").starts_with(name));
        }
    }

    // spec: docs/specs/popup.md#4
    #[test]
    fn without_a_distance_there_is_room_above_the_dock() {
        let at = |place, offset| Style { place, offset, ..Style::default() };
        assert_eq!(at(Place::Bottom, None).offsets(90.), (24., 84.));
        assert_eq!(at(Place::Bottom, None).offsets(0.), (24., 160.), "the Dock is hidden");
        assert_eq!(at(Place::TopLeft, None).offsets(0.), (24., 24.));
        assert_eq!(at(Place::BottomRight, Some(7)).offsets(0.), (7., 7.));
    }
}
