//! Themes as data: light and dark palettes plus shape tokens.
//!
//! Built-in themes are bundled TOML files; a user can drop another `.toml` file
//! into the themes folder and select it by its `id`.

// spec: docs/specs/look.md

use crate::{
    problem::Problem,
    world::{Place, World},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub const SANS: &str = "Bricolage Grotesque";
pub const MONO: &str = "JetBrainsMono Nerd Font Mono";

/// The folder of the user's own themes inside that of the config.
pub const FOLDER: &str = "themes";

/// `themes/reef.toml`
pub fn file(id: &str) -> String {
    format!("{FOLDER}/{id}.toml")
}

const BUILTIN_TOML: &[&str] = &[
    include_str!("themes/quiet.toml"),
    include_str!("themes/neo-brutalism.toml"),
    include_str!("themes/console.toml"),
    include_str!("themes/catppuccin.toml"),
    include_str!("themes/tokyo-night.toml"),
];

/// An opaque sRGB color, written as `#RRGGBB` in TOML.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color(u32);

impl Color {
    pub fn to_u32(self) -> u32 {
        self.0
    }

    pub fn parse(hex: &str) -> Result<Self, String> {
        let digits =
            hex.strip_prefix('#').ok_or_else(|| format!("color {hex:?} must start with '#'"))?;
        if digits.len() != 6 || digits.starts_with('+') {
            return Err(format!("color {hex:?} must be #RRGGBB"));
        }
        let value = u32::from_str_radix(digits, 16);
        value.map(Self).map_err(|_| format!("color {hex:?} must be #RRGGBB"))
    }

    /// Relative luminance per WCAG 2.1.
    pub fn luminance(self) -> f32 {
        let channel = |byte: u8| {
            let value = f32::from(byte) / 255.0;
            if value <= 0.04045 {
                value / 12.92
            } else {
                ((value + 0.055) / 1.055).powf(2.4)
            }
        };
        let [_, red, green, blue] = self.0.to_be_bytes().map(channel);
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    }

    /// WCAG 2.1 contrast ratio of two opaque colors (1.0 to 21.0).
    pub fn contrast(self, other: Self) -> f32 {
        let left = self.luminance();
        let right = other.luminance();
        (left.max(right) + 0.05) / (left.min(right) + 0.05)
    }
}

impl fmt::Display for Color {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "#{:06X}", self.0)
    }
}

impl Serialize for Color {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Shadow {
    #[default]
    Soft,
    Hard,
    None,
}

/// How the active pane shows that it has keyboard focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FocusStyle {
    /// 2px accent top bar and 1px accent frame.
    #[default]
    Bar,
    /// Thick accent border and full hard shadow on the active card.
    Card,
    /// Inverted accent/accent_ink header bar.
    Invert,
}

/// Frame decoration of the window bars and canvas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Chrome {
    #[default]
    Plain,
    /// Faint gator teeth along the top and bottom bars.
    Teeth,
    /// Dotted canvas with floating cards.
    Dots,
    /// Double rule on the bars and square eyes.
    Rule,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shape {
    /// Standard corner radius in px (buttons, inputs). 0 for square.
    pub radius: f32,
    /// Card and dialog corner radius in px.
    pub card_radius: f32,
    /// Border thickness in px.
    pub edge: f32,
    /// Left bar thickness of the selected row in px.
    pub row_edge: f32,
    /// Alternate every second row with `palette.stripe`.
    pub row_stripe: bool,
    pub shadow: Shadow,
    /// Offset in px when `shadow == Shadow::Hard`.
    pub shadow_offset: f32,
    pub focus: FocusStyle,
    pub chrome: Chrome,
    pub sans: String,
    pub mono: String,
    /// Font weight for titles (700 = bold, 800 = extra-bold).
    pub strong_weight: u16,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            radius: 6.0,
            card_radius: 10.0,
            edge: 1.0,
            row_edge: 3.0,
            row_stripe: false,
            shadow: Shadow::Soft,
            shadow_offset: 3.0,
            focus: FocusStyle::Bar,
            chrome: Chrome::Plain,
            sans: SANS.to_string(),
            mono: MONO.to_string(),
            strong_weight: 700,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    /// The page behind the panels.
    pub canvas: Color,
    /// Every second row of the list when `shape.row_stripe` is set.
    pub stripe: Color,
    /// The hard shadow of neo-brutalism, and the edge of its stickers.
    #[serde(default)]
    pub shadow: Color,
    pub surface: Color,
    pub raised: Color,
    pub ink: Color,
    pub muted: Color,
    /// Lines inside a panel.
    pub hairline: Color,
    /// Borders of buttons and fields.
    pub line: Color,
    /// The bars above and below the panels.
    pub gator: Color,
    pub gator_ink: Color,
    pub select: Color,
    pub select_ink: Color,
    /// The band behind matched letters.
    pub hit: Color,
    pub accent: Color,
    pub accent_ink: Color,
    pub error: Color,
    pub error_ink: Color,
    pub wait: Color,
}

impl Palette {
    /// Every `(label, text, fill)` pair that the UI draws text on.
    pub fn text_pairs(self) -> [(&'static str, Color, Color); 13] {
        [
            ("ink/surface", self.ink, self.surface),
            ("ink/raised", self.ink, self.raised),
            ("muted/surface", self.muted, self.surface),
            ("muted/raised", self.muted, self.raised),
            ("gator", self.gator_ink, self.gator),
            ("placeholder/gator", self.muted, self.gator),
            ("select", self.select_ink, self.select),
            ("ink/hit", self.ink, self.hit),
            ("ink/stripe", self.ink, self.stripe),
            ("muted/stripe", self.muted, self.stripe),
            ("accent/surface", self.accent, self.surface),
            ("accent", self.accent_ink, self.accent),
            ("error", self.error_ink, self.error),
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Theme {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub about: String,
    #[serde(default)]
    pub shape: Shape,
    pub light: Palette,
    pub dark: Palette,
}

impl Theme {
    pub fn palette(&self, dark: bool) -> Palette {
        if dark {
            self.dark
        } else {
            self.light
        }
    }
}

/// Text that is hard to read: its name, whether it is the dark one, and the
/// contrast. WCAG asks for 4.5.
pub fn faint(theme: &Theme) -> Vec<(&'static str, bool, f32)> {
    let of = |dark: bool| {
        let pairs = theme.palette(dark).text_pairs().into_iter();
        pairs.filter_map(move |(name, text, fill)| {
            let contrast = text.contrast(fill);
            (contrast < 4.5).then_some((name, dark, contrast))
        })
    };
    of(false).chain(of(true)).collect()
}

/// The file of a new theme that starts as a copy of this one.
pub fn copy(theme: &Theme, id: &str, name: &str) -> Result<String, Problem> {
    let copy = Theme {
        id: id.to_string(),
        name: name.to_string(),
        about: format!("Made from {}.", theme.name),
        ..theme.clone()
    };
    let text = toml::to_string(&copy)
        .map_err(|error| Problem::new("Cannot copy the theme").because(error))?;
    Ok(format!(
        "# Save this file, and it shows the change at once.\n# Colors are #RRGGBB. [light] and [dark] hold the two sides, [shape] the corners,\n# lines, shadows and fonts.\n\n{text}"
    ))
}

/// A free name for a copy of `id`: `quiet-copy`, then `quiet-copy-2`.
pub fn copy_id(id: &str, taken: impl Fn(&str) -> bool) -> String {
    crate::free_name(&format!("{id}-copy"), taken)
}

/// Parse a theme from TOML text.
pub fn parse(text: &str) -> Result<Theme, Problem> {
    toml::from_str::<Theme>(text)
        .map_err(|error| Problem::new("The theme file has a mistake").because(error))
}

/// All five built-in themes in display order.
pub fn builtin() -> Vec<Theme> {
    BUILTIN_TOML.iter().map(|text| parse(text).expect("built-in theme TOML is valid")).collect()
}

/// Whether a built-in theme has this id, also when a file took its place.
pub fn is_builtin(id: &str) -> bool {
    builtin().iter().any(|theme| theme.id.eq_ignore_ascii_case(id))
}

/// The themes that there are, built in and in the folder of the user, and the
/// files that are none. An id counts with small and capital letters alike.
#[derive(Clone, Debug)]
pub struct Themes {
    /// Never empty.
    all: Vec<Theme>,
    /// The id of each file with a mistake.
    pub broken: Vec<(String, Problem)>,
}

impl Default for Themes {
    fn default() -> Self {
        Self { all: builtin(), broken: Vec::new() }
    }
}

impl Themes {
    /// The name of a file is the id of its theme.
    pub fn read(world: &dyn World) -> Self {
        let mut themes = Self::default();
        let names = world.list(Place::Config, FOLDER).unwrap_or_else(|problem| {
            themes.broken.push((FOLDER.to_string(), problem));
            Vec::new()
        });
        for id in names.iter().filter_map(|name| name.strip_suffix(".toml")) {
            let read = world.read(Place::Config, &file(id));
            match read.and_then(|text| parse(&text.unwrap_or_default())) {
                Ok(theme) => themes.add(Theme { id: id.to_string(), ..theme }),
                Err(problem) => themes.broken.push((id.to_string(), problem)),
            }
        }
        themes
    }

    /// A file with the name of a built-in theme replaces it.
    fn add(&mut self, theme: Theme) {
        self.all.retain(|have| !have.id.eq_ignore_ascii_case(&theme.id));
        self.all.push(theme);
    }

    pub fn all(&self) -> &[Theme] {
        &self.all
    }

    pub fn at(&self, id: &str) -> Option<usize> {
        self.all.iter().position(|theme| theme.id.eq_ignore_ascii_case(id))
    }

    /// Without the one with this id, the first one.
    pub fn get(&self, id: &str) -> &Theme {
        &self.all[self.at(id).unwrap_or(0)]
    }

    /// The one so many places further on. After the last comes the first.
    pub fn beside(&self, id: &str, by: isize) -> &Theme {
        let at = self.at(id).unwrap_or(0) as isize + by;
        &self.all[at.rem_euclid(self.all.len() as isize) as usize]
    }

    /// Why there is no theme with this id.
    pub fn lacks(&self, id: &str) -> Option<Problem> {
        if self.at(id).is_some() {
            return None;
        }
        let broken = self.broken.iter().find(|(broken, _)| broken.eq_ignore_ascii_case(id));
        Some(broken.map(|(_, problem)| problem.clone()).unwrap_or_else(|| {
            let why = format!("It is not built in, and {} is not in the config folder.", file(id));
            Problem::new(format!("There is no theme {id:?}")).because(why)
        }))
    }
}

/// The hue of a tag (0.0..1.0): FNV-1a over its bytes, matching the other front ends.
pub fn tag_hue(tag: &str) -> f32 {
    let hash = tag
        .bytes()
        .fold(2_166_136_261_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(16_777_619));
    (hash % 360) as f32 / 360.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Memory;

    // spec: docs/specs/look.md#3
    #[test]
    fn the_built_in_themes_are_whole_and_easy_to_read() {
        let themes = builtin();
        let ids = themes.iter().map(|theme| theme.id.as_str());
        assert!(ids.eq(["quiet", "neo-brutalism", "console", "catppuccin", "tokyo-night"]));
        for theme in &themes {
            assert!(!theme.name.is_empty() && !theme.license.is_empty(), "{}", theme.id);
            assert_eq!(faint(theme), [], "{}", theme.id);
        }
    }

    #[test]
    fn a_copy_is_a_theme_of_its_own() {
        let quiet = Themes::default().get("Quiet").clone();
        assert_eq!(copy_id("quiet", |id| id == "quiet-copy"), "quiet-copy-2");
        let text = copy(&quiet, "mine", "Mine").expect("it writes");
        let mut copy = parse(&text).expect("it reads");
        assert_eq!((copy.id.as_str(), copy.name.as_str()), ("mine", "Mine"));
        assert_eq!(
            (&copy.light, &copy.dark, &copy.shape),
            (&quiet.light, &quiet.dark, &quiet.shape)
        );
        // A contrast of 4.
        copy.dark.surface = Color(0xFFFFFF);
        copy.dark.muted = Color(0x808080);
        assert!(faint(&copy).iter().any(|(name, dark, _)| *name == "muted/surface" && *dark));
    }

    #[test]
    fn a_theme_is_found_whatever_the_case_of_its_id() {
        let own = copy(Themes::default().get("quiet"), "x", "Mine").expect("it writes");
        let world = Memory::new(|job| job())
            .with(Place::Config, "themes/mine.toml", &own)
            .with(Place::Config, "themes/Console.toml", &own)
            .with(Place::Config, "themes/bad.toml", "id = 1");
        let themes = Themes::read(&world);
        let ids = ["Mine", "TOKYO-NIGHT", "console", "gone"].map(|id| themes.get(id).id.as_str());
        assert_eq!(ids, ["mine", "tokyo-night", "Console", "quiet"]);
        assert_eq!(themes.all().len(), 6, "a file takes the place of a built-in one");
        assert_eq!(themes.beside("quiet", -1).id, themes.all()[5].id);
        assert!(themes.lacks("Quiet").is_none());
        assert!(themes.lacks("bad").expect("broken").title.contains("mistake"));
        assert!(themes.lacks("gone").expect("nowhere").title.contains("gone"));
    }

    // spec: docs/specs/look.md#9
    #[test]
    fn a_tag_keeps_its_color() {
        assert_eq!((tag_hue("maps") * 360.0).round(), 126.0);
    }

    #[test]
    fn a_mistake_in_a_theme_says_so() {
        for color in ["123456", "#12345", "#ZZZZZZ", "#+12345"] {
            assert!(Color::parse(color).is_err(), "{color}");
        }
        assert!(parse("id = 42").expect_err("no theme").title.contains("theme"));
    }
}
