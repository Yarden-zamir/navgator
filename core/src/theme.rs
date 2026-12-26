//! Themes as data: light and dark palettes plus shape tokens.
//!
//! Built-in themes are bundled TOML files; a user can drop another `.toml` file
//! into the themes folder and select it by its `id`.

use crate::problem::Problem;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub const SANS: &str = "Bricolage Grotesque";
pub const MONO: &str = "JetBrainsMono Nerd Font Mono";

const BUILTIN_TOML: &[&str] = &[
    include_str!("themes/quiet.toml"),
    include_str!("themes/neo-brutalism.toml"),
    include_str!("themes/console.toml"),
    include_str!("themes/catppuccin.toml"),
    include_str!("themes/tokyo-night.toml"),
];

/// An opaque sRGB color, written as `#RRGGBB` in TOML.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub const fn from_u32(value: u32) -> Self {
        Self {
            r: ((value >> 16) & 0xFF) as u8,
            g: ((value >> 8) & 0xFF) as u8,
            b: (value & 0xFF) as u8,
        }
    }

    pub const fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    pub fn parse(hex: &str) -> Result<Self, String> {
        let digits = hex
            .strip_prefix('#')
            .ok_or_else(|| format!("color {hex:?} must start with '#'"))?;
        if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(format!("color {hex:?} must be #RRGGBB"));
        }
        let value = u32::from_str_radix(digits, 16)
            .map_err(|_| format!("color {hex:?} is not valid hex"))?;
        Ok(Self::from_u32(value))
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
        0.2126 * channel(self.r) + 0.7152 * channel(self.g) + 0.0722 * channel(self.b)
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
        write!(out, "#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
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
        "# Save this file, and navgator shows the change at once.\n# Colors are #RRGGBB. [light] and [dark] hold the two sides, [shape] the corners,\n# lines, shadows and fonts.\n\n{text}"
    ))
}

/// A free name for a copy of `id`: `quiet-copy`, then `quiet-copy-2`.
pub fn copy_id(id: &str, taken: impl Fn(&str) -> bool) -> String {
    let first = format!("{id}-copy");
    if !taken(&first) {
        return first;
    }
    (2..)
        .map(|number| format!("{first}-{number}"))
        .find(|id| !taken(id))
        .expect("there is always another number")
}

/// Parse a theme from TOML text.
pub fn parse(text: &str) -> Result<Theme, Problem> {
    toml::from_str::<Theme>(text)
        .map_err(|error| Problem::new("The theme file has a mistake").because(error))
}

/// All five built-in themes in display order.
pub fn builtin() -> Vec<Theme> {
    BUILTIN_TOML
        .iter()
        .map(|text| parse(text).expect("built-in theme TOML is valid"))
        .collect()
}

/// Find a built-in theme by id (case-insensitive).
pub fn find(id: &str) -> Option<Theme> {
    builtin()
        .into_iter()
        .find(|theme| theme.id.eq_ignore_ascii_case(id))
}

/// Find a theme by id in `custom` first, then built-ins, falling back to Quiet.
pub fn resolve(id: &str, custom: &[Theme]) -> Theme {
    if let Some(theme) = custom
        .iter()
        .find(|theme| theme.id.eq_ignore_ascii_case(id))
    {
        return theme.clone();
    }
    find(id).unwrap_or_else(|| parse(BUILTIN_TOML[0]).expect("quiet theme is valid"))
}

/// The hue of a tag (0.0..1.0): FNV-1a over its bytes, matching the other front ends.
pub fn tag_hue(tag: &str) -> f32 {
    let hash = tag.bytes().fold(2_166_136_261_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    });
    (hash % 360) as f32 / 360.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_five_builtin_themes_parse_and_roundtrip() {
        let themes = builtin();
        let ids: Vec<&str> = themes.iter().map(|theme| theme.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "quiet",
                "neo-brutalism",
                "console",
                "catppuccin",
                "tokyo-night"
            ]
        );
        for theme in &themes {
            assert!(!theme.name.is_empty(), "{} has a name", theme.id);
            assert!(!theme.license.is_empty(), "{} has a license", theme.id);
            let serialized = toml::to_string(theme).expect("serializes");
            let parsed = parse(&serialized).expect("re-parses");
            assert_eq!(&parsed, theme, "roundtrip {}", theme.id);
        }
    }

    #[test]
    fn text_has_enough_contrast_in_every_builtin_theme() {
        for theme in builtin() {
            for dark in [false, true] {
                let palette = theme.palette(dark);
                for (name, text, fill) in palette.text_pairs() {
                    let ratio = text.contrast(fill);
                    assert!(
                        ratio >= 4.5,
                        "{} {name} dark={dark} is {ratio:.2} ({text} on {fill})",
                        theme.id
                    );
                }
            }
        }
    }

    #[test]
    fn resolve_prefers_custom_and_falls_back_to_quiet() {
        let mut custom = find("catppuccin").expect("catppuccin exists");
        custom.id = "custom-pastel".to_string();
        custom.name = "Custom Pastel".to_string();

        assert_eq!(
            resolve("custom-pastel", &[custom.clone()]).id,
            "custom-pastel"
        );
        assert_eq!(resolve("TOKYO-NIGHT", &[custom.clone()]).id, "tokyo-night");
        assert_eq!(resolve("missing-theme", &[custom]).id, "quiet");
    }

    #[test]
    fn a_copy_is_a_theme_of_its_own() {
        let quiet = find("quiet").expect("it is built in");
        let taken = ["quiet-copy"];
        let id = copy_id("quiet", |id| taken.contains(&id));
        assert_eq!(id, "quiet-copy-2");
        let mut copy = parse(&copy(&quiet, &id, "Mine").expect("it writes")).expect("it reads");
        assert_eq!((copy.id.as_str(), copy.name.as_str()), (&*id, "Mine"));
        assert_eq!((&copy.light, &copy.shape), (&quiet.light, &quiet.shape));
        assert!(faint(&copy).is_empty());
        copy.dark.muted = copy.dark.surface;
        assert!(faint(&copy)
            .iter()
            .any(|(name, dark, _)| *name == "muted/surface" && *dark));
    }

    #[test]
    fn invalid_color_or_toml_returns_problem() {
        assert!(Color::parse("123456").is_err());
        assert!(Color::parse("#12345").is_err());
        assert!(Color::parse("#ZZZZZZ").is_err());
        let problem = parse("id = 42").expect_err("invalid theme");
        assert!(problem.title.contains("theme"));
    }

    #[test]
    fn tag_hue_matches_fnv1a() {
        assert_eq!(tag_hue("a"), (0xe40c_292c_u32 % 360) as f32 / 360.0);
    }
}
