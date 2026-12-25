//! Colors, fonts and the painted parts of the frame.
//!
//! Each theme has a light and a dark palette and its own shapes:
//!
//! - Quiet: neutral surfaces, thin lines and one green. The gator shows only
//!   in the frame, as two small eyes and a faint edge of teeth.
//! - Neo-brutalism: cards with thick ink borders and hard shadows on a dotted
//!   lilac canvas.
//! - Console: one monospaced font, square corners and an inverted selection.
//!   Striped printer paper when light, an amber screen when dark.

use gpui::{
    canvas, div, fill, point,
    prelude::{FluentBuilder, *},
    px, rems, rgb, size, App, Bounds, BoxShadow, Div, FontWeight, Hsla, IntoElement, PathBuilder,
    Pixels, Styled, Window,
};
use gpui_component::{Theme, ThemeMode};
use navgator::{
    appearance::ghostty_font_size,
    engine::Settings,
    model::{AppTheme, ThemeColors},
};
use std::{borrow::Cow, sync::OnceLock};

pub const SANS: &str = "Bricolage Grotesque";
pub const MONO: &str = "JetBrainsMono Nerd Font Mono";

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub theme: AppTheme,
    pub dark: bool,
    /// The page behind the panels. Only neo-brutalism shows it.
    pub canvas: Hsla,
    /// Every second row of the list.
    pub stripe: Hsla,
    /// The hard shadow of neo-brutalism, and the edge of its stickers.
    pub shadow: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    /// Lines inside a panel.
    pub hairline: Hsla,
    /// Borders of buttons and fields.
    pub line: Hsla,
    /// The bars above and below the panels.
    pub gator: Hsla,
    pub gator_ink: Hsla,
    pub select: Hsla,
    pub select_ink: Hsla,
    /// The band behind matched letters.
    pub hit: Hsla,
    pub accent: Hsla,
    pub accent_ink: Hsla,
    pub error: Hsla,
    pub error_ink: Hsla,
    pub wait: Hsla,
}

impl gpui::Global for Palette {}

fn hex(value: u32) -> Hsla {
    rgb(value).into()
}

impl Palette {
    fn quiet_light() -> Self {
        Self {
            theme: AppTheme::Quiet,
            dark: false,
            canvas: hex(0xFCFDFC),
            stripe: hex(0xFCFDFC),
            shadow: gpui::black(),
            surface: hex(0xFCFDFC),
            raised: hex(0xF1F5F2),
            ink: hex(0x1F2722),
            muted: hex(0x5A675F),
            hairline: hex(0xDCE4DE),
            line: hex(0xB9C6BD),
            gator: hex(0xE6F0E8),
            gator_ink: hex(0x1F2722),
            select: hex(0xDDEEE1),
            select_ink: hex(0x17211B),
            hit: hex(0xCBE8D2),
            accent: hex(0x2C7549),
            accent_ink: hex(0xFFFFFF),
            error: hex(0xFBEAEA),
            error_ink: hex(0x9A2F36),
            wait: hex(0xF6E7B8),
        }
    }

    fn quiet_dark() -> Self {
        Self {
            theme: AppTheme::Quiet,
            dark: true,
            canvas: hex(0x161A18),
            stripe: hex(0x161A18),
            shadow: gpui::black(),
            surface: hex(0x161A18),
            raised: hex(0x1F2522),
            ink: hex(0xDDE4DF),
            muted: hex(0x97A49B),
            hairline: hex(0x29312C),
            line: hex(0x455149),
            gator: hex(0x1C2520),
            gator_ink: hex(0xDDE4DF),
            select: hex(0x26372D),
            select_ink: hex(0xF0F5F1),
            hit: hex(0x2F5540),
            accent: hex(0x7CC596),
            accent_ink: hex(0x11201A),
            error: hex(0x38211F),
            error_ink: hex(0xEDA9A3),
            wait: hex(0xE3CF8F),
        }
    }

    fn neo_light() -> Self {
        Self {
            theme: AppTheme::NeoBrutalism,
            dark: false,
            canvas: hex(0xE4E7FF),
            stripe: hex(0xFFFFFF),
            shadow: hex(0x000000),
            surface: hex(0xFFFFFF),
            raised: hex(0xF1F2FF),
            ink: hex(0x000000),
            muted: hex(0x3D3D5C),
            hairline: hex(0x000000),
            line: hex(0x000000),
            gator: hex(0xE4E7FF),
            gator_ink: hex(0x000000),
            select: hex(0xFFE14D),
            select_ink: hex(0x000000),
            hit: hex(0xD5CBFF),
            accent: hex(0x6C5CE7),
            accent_ink: hex(0xFFFFFF),
            error: hex(0xFFE3E9),
            error_ink: hex(0xB0002A),
            wait: hex(0xFFE14D),
        }
    }

    fn neo_dark() -> Self {
        Self {
            theme: AppTheme::NeoBrutalism,
            dark: true,
            canvas: hex(0x15122B),
            stripe: hex(0x262147),
            shadow: hex(0xB9A8FF),
            surface: hex(0x262147),
            raised: hex(0x1D1938),
            ink: hex(0xF3F0FF),
            muted: hex(0xBDB6E6),
            hairline: hex(0xF3F0FF),
            line: hex(0xF3F0FF),
            gator: hex(0x15122B),
            gator_ink: hex(0xF3F0FF),
            select: hex(0x6C5CE7),
            select_ink: hex(0xFFFFFF),
            hit: hex(0x4F43A8),
            accent: hex(0xB9A8FF),
            accent_ink: hex(0x000000),
            error: hex(0x3A1830),
            error_ink: hex(0xFF8A8A),
            wait: hex(0xFFE14D),
        }
    }

    fn console_light() -> Self {
        Self {
            theme: AppTheme::Console,
            dark: false,
            canvas: hex(0xFBFBF7),
            stripe: hex(0xEAF0F8),
            shadow: gpui::black(),
            surface: hex(0xFBFBF7),
            raised: hex(0xDDE7F4),
            ink: hex(0x14213D),
            muted: hex(0x4A5876),
            hairline: hex(0xC3CFE0),
            line: hex(0x6B7A99),
            gator: hex(0xFBFBF7),
            gator_ink: hex(0x14213D),
            select: hex(0x14213D),
            select_ink: hex(0xFBFBF7),
            hit: hex(0xF9D9CF),
            accent: hex(0xB23A1E),
            accent_ink: hex(0xFFFFFF),
            error: hex(0xF9E0DA),
            error_ink: hex(0x8F2410),
            wait: hex(0xF6E08A),
        }
    }

    fn console_dark() -> Self {
        Self {
            theme: AppTheme::Console,
            dark: true,
            canvas: hex(0x120E08),
            stripe: hex(0x18130B),
            shadow: gpui::black(),
            surface: hex(0x120E08),
            raised: hex(0x241B0E),
            ink: hex(0xFFC873),
            muted: hex(0xBC8F4E),
            hairline: hex(0x3B2D17),
            line: hex(0x7A5E2E),
            gator: hex(0x120E08),
            gator_ink: hex(0xFFC873),
            select: hex(0xFFB547),
            select_ink: hex(0x1A1206),
            hit: hex(0x5C3F10),
            accent: hex(0xFFDFA3),
            accent_ink: hex(0x1A1206),
            error: hex(0x3A1710),
            error_ink: hex(0xFF9C85),
            wait: hex(0xFFE08A),
        }
    }

    pub fn new(theme: AppTheme, dark: bool) -> Self {
        match (theme, dark) {
            (AppTheme::Quiet, false) => Self::quiet_light(),
            (AppTheme::Quiet, true) => Self::quiet_dark(),
            (AppTheme::NeoBrutalism, false) => Self::neo_light(),
            (AppTheme::NeoBrutalism, true) => Self::neo_dark(),
            (AppTheme::Console, false) => Self::console_light(),
            (AppTheme::Console, true) => Self::console_dark(),
        }
    }

    /// `theme` in the version for the `ui.theme` config value, which gator
    /// already resolved against the system appearance.
    pub fn for_settings(theme: AppTheme, settings: &Settings) -> Self {
        Self::new(theme, settings.theme.text == ThemeColors::dark().text)
    }

    pub fn is_neo(&self) -> bool {
        self.theme == AppTheme::NeoBrutalism
    }

    pub fn is_console(&self) -> bool {
        self.theme == AppTheme::Console
    }

    /// The font of names, titles and buttons.
    pub fn sans(&self) -> &'static str {
        if self.is_console() {
            MONO
        } else {
            SANS
        }
    }

    /// The weight of titles.
    pub fn strong(&self) -> FontWeight {
        if self.is_neo() {
            FontWeight::EXTRA_BOLD
        } else {
            FontWeight::BOLD
        }
    }

    /// The edge of buttons, fields and cards.
    pub fn edge(&self) -> Pixels {
        px(if self.is_neo() { 2. } else { 1. })
    }

    /// `quiet` in the theme that has soft corners, else the corner of the theme.
    pub fn corner(&self, quiet: f32) -> Pixels {
        px(match self.theme {
            AppTheme::Quiet => quiet,
            AppTheme::NeoBrutalism => 4.,
            AppTheme::Console => 0.,
        })
    }

    /// The left edge of the selected row.
    pub fn row_edge(&self) -> Pixels {
        px(match self.theme {
            AppTheme::Quiet => 3.,
            AppTheme::NeoBrutalism => 8.,
            AppTheme::Console => 0.,
        })
    }

    pub fn hard_shadow(&self, offset: f32) -> Vec<BoxShadow> {
        vec![BoxShadow {
            color: self.shadow,
            offset: point(px(offset), px(offset)),
            blur_radius: px(0.),
            spread_radius: px(0.),
            inset: false,
        }]
    }

    pub fn get(cx: &App) -> Self {
        *cx.global::<Self>()
    }

    /// Install the palette for our views and for the component library.
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
        let mode = if self.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, None, cx);
        Theme::update(cx, |theme| {
            theme.font_family = self.sans().into();
            theme.mono_font_family = MONO.into();
            theme.radius = self.corner(4.);
            let colors = &mut theme.colors;
            colors.background = gpui::transparent_black();
            colors.foreground = self.ink;
            colors.muted = self.raised;
            colors.muted_foreground = self.muted;
            colors.border = self.hairline;
            colors.input = self.line;
            colors.caret = self.accent;
            colors.ring = self.accent;
            colors.link = self.accent;
            colors.link_hover = self.accent;
            colors.selection = self.accent.opacity(0.3);
            colors.primary = self.accent;
            colors.primary_foreground = self.accent_ink;
            colors.popover = self.surface;
            colors.popover_foreground = self.ink;
            colors.table_head = self.raised;
            colors.table_head_foreground = self.ink;
            colors.scrollbar_thumb = self.muted.opacity(0.5);
            colors.scrollbar_thumb_hover = self.muted;
        });
    }
}

pub fn load_fonts(cx: &App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        include_bytes!("../assets/fonts/BricolageGrotesque-Regular.ttf").into(),
        include_bytes!("../assets/fonts/BricolageGrotesque-Bold.ttf").into(),
        include_bytes!("../assets/fonts/BricolageGrotesque-ExtraBold.ttf").into(),
        include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Regular.ttf").into(),
        include_bytes!("../assets/fonts/JetBrainsMonoNerdFontMono-Bold.ttf").into(),
    ];
    cx.text_system()
        .add_fonts(fonts)
        .expect("the bundled fonts load");
}

/// Body text size: `[app]`, then `[web]`, then Ghostty, then 14 points.
pub fn font_size(settings: &Settings) -> f32 {
    let size = settings
        .app
        .font_size
        .or(settings.web.font_size)
        .or_else(|| {
            static GHOSTTY: OnceLock<Option<f64>> = OnceLock::new();
            *GHOSTTY.get_or_init(|| {
                let home = gator::config::home_dir().ok()?;
                ghostty_font_size(&home).ok().flatten()
            })
        })
        .unwrap_or(14.);
    size as f32
}

/// The hue of a tag: FNV-1a over its bytes, as in the terminal UI and the
/// web app, so a tag keeps its color everywhere.
pub fn tag_hue(tag: &str) -> f32 {
    let hash = tag.bytes().fold(2_166_136_261_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    });
    (hash % 360) as f32 / 360.
}

/// The shadow under menus and dialogs.
fn soft_shadow(palette: &Palette) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: gpui::black().opacity(if palette.dark { 0.45 } else { 0.14 }),
        offset: point(px(0.), px(8.)),
        blur_radius: px(28.),
        spread_radius: px(0.),
        inset: false,
    }]
}

pub trait Shapes: Styled + FluentBuilder + Sized {
    /// Thin border and small radius.
    fn outlined(self, palette: &Palette) -> Self {
        self.border(palette.edge())
            .border_color(palette.line)
            .rounded(palette.corner(6.))
    }

    /// A surface above the page.
    fn card(self, palette: &Palette) -> Self {
        self.border(palette.edge())
            .border_color(palette.line)
            .rounded(palette.corner(10.))
            .bg(palette.surface)
            .shadow(match palette.theme {
                AppTheme::Quiet => soft_shadow(palette),
                AppTheme::NeoBrutalism => palette.hard_shadow(4.),
                AppTheme::Console => Vec::new(),
            })
    }

    /// Small section label.
    fn label(self, palette: &Palette) -> Self {
        self.text_size(rems(0.74))
            .text_color(palette.muted)
            .when(palette.is_neo(), |label| {
                label.font_weight(palette.strong())
            })
    }
}

impl<T: Styled + FluentBuilder> Shapes for T {}

/// The room around a panel of neo-brutalism. The hard shadow falls into it.
const GAP: f32 = 0.45;

/// The dots of the canvas. `clear` is the margin outside which a card covers
/// them, so nothing hidden is painted.
pub fn dots(palette: Palette, clear: Option<f32>) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_dots(palette, clear, bounds, window),
    )
}

/// One grid over the whole window, so the parts of the canvas fit together.
fn paint_dots(palette: Palette, clear: Option<f32>, bounds: Bounds<Pixels>, window: &mut Window) {
    const STEP: f32 = 16.;
    const START: f32 = 3.;
    let color = palette.ink.opacity(if palette.dark { 0.16 } else { 0.2 });
    let margin = clear.map(|rems| window.rem_size() * rems);
    let first = |from: Pixels| ((from - px(START)) / px(STEP)).ceil() as i32;
    for row in first(bounds.top())..first(bounds.bottom()) {
        let y = px(START + STEP * row as f32);
        for column in first(bounds.left())..first(bounds.right()) {
            let x = px(START + STEP * column as f32);
            let covered = margin.is_some_and(|margin| {
                x > bounds.left() + margin
                    && x < bounds.right() - margin
                    && y > bounds.top() + margin
                    && y < bounds.bottom() - margin
            });
            if !covered {
                let dot = Bounds::new(point(x, y), size(px(2.), px(2.)));
                window.paint_quad(fill(dot, color).corner_radii(px(1.)));
            }
        }
    }
}

/// The place of one panel: a card on the canvas, or plain page.
pub fn panel(palette: &Palette, content: impl IntoElement) -> Div {
    let place = div().size_full().relative();
    if !palette.is_neo() {
        return place.child(content);
    }
    place
        .p(rems(GAP))
        .child(dots(*palette, Some(GAP)).absolute().inset_0())
        .child(
            div()
                .size_full()
                .card(palette)
                .overflow_hidden()
                .child(content),
        )
}

/// The length of a tooth in rems.
pub const TOOTH: f32 = 0.34;

#[derive(Clone, Copy, PartialEq)]
pub enum Jaw {
    Upper,
    Lower,
}

/// A bar whose inner edge is a faint row of teeth.
pub fn jaw(side: Jaw, palette: Palette) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| paint_jaw(side, palette, bounds, window),
    )
}

fn paint_jaw(side: Jaw, palette: Palette, bounds: Bounds<Pixels>, window: &mut Window) {
    let tooth = window.rem_size() * TOOTH;
    let teeth = (bounds.size.width / (tooth * 2.4)).floor().max(1.);
    let width = bounds.size.width / teeth;
    // `gum` is the edge the teeth grow from, `tip` where they end.
    let (gum, tip) = match side {
        Jaw::Upper => (bounds.bottom() - tooth, bounds.bottom()),
        Jaw::Lower => (bounds.top() + tooth, bounds.top()),
    };
    let bar = match side {
        Jaw::Upper => Bounds::from_corners(bounds.origin, point(bounds.right(), gum)),
        Jaw::Lower => Bounds::from_corners(point(bounds.left(), gum), bounds.bottom_right()),
    };
    if palette.theme != AppTheme::Quiet {
        window.paint_quad(fill(bounds, palette.gator));
        if palette.is_neo() {
            paint_dots(palette, None, bounds, window);
        }
        if palette.is_console() {
            // A double rule instead of teeth.
            for offset in [px(0.), px(3.)] {
                let top = match side {
                    Jaw::Upper => bounds.bottom() - px(1.) - offset,
                    Jaw::Lower => bounds.top() + offset,
                };
                let rule = Bounds::new(point(bounds.left(), top), size(bounds.size.width, px(1.)));
                window.paint_quad(fill(rule, palette.line));
            }
        }
        return;
    }
    window.paint_quad(fill(bar, palette.gator));

    let mut edge = PathBuilder::fill();
    edge.move_to(point(bounds.left(), gum));
    for index in 0..teeth as usize {
        let left = bounds.left() + width * index as f32;
        edge.line_to(point(left + width / 2., tip));
        edge.line_to(point(left + width, gum));
    }
    edge.close();
    if let Ok(path) = edge.build() {
        window.paint_path(path, palette.gator);
    }
}

/// Two small eyes that show state: the pupils follow the selection through
/// the list (`look` from 0 to 1) and the lids close while navgator loads.
pub fn eyes(palette: Palette, look: f32, busy: bool) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let radius = bounds.size.height / 2.;
            let round = if palette.is_console() { px(0.) } else { radius };
            for index in 0..2 {
                let center = point(
                    bounds.left() + radius + radius * 2.4 * index as f32,
                    bounds.top() + radius,
                );
                if busy {
                    let lid = Bounds::centered_at(center, size(radius * 1.6, px(2.)));
                    window.paint_quad(fill(lid, palette.accent).corner_radii(px(1.)));
                    continue;
                }
                let ball = Bounds::centered_at(center, size(radius * 2., radius * 2.));
                window.paint_quad(fill(ball, palette.accent).corner_radii(round));
                if palette.is_neo() {
                    // Yellow eyes with a thick ink ring.
                    window.paint_quad(fill(ball, palette.line).corner_radii(radius));
                    let inner = radius - px(2.);
                    let white = Bounds::centered_at(center, size(inner * 2., inner * 2.));
                    window.paint_quad(fill(white, palette.wait).corner_radii(inner));
                }
                let travel = radius * 0.7;
                let pupil = point(
                    center.x,
                    center.y - travel / 2. + travel * look.clamp(0., 1.),
                );
                window.paint_quad(
                    fill(
                        Bounds::centered_at(pupil, size(radius * 0.42, radius * 0.95)),
                        if palette.is_neo() {
                            gpui::black()
                        } else {
                            palette.accent_ink
                        },
                    )
                    .corner_radii(round * 0.21),
                );
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG contrast ratio of two opaque colors.
    fn contrast(left: Hsla, right: Hsla) -> f32 {
        let luminance = |color: Hsla| {
            let rgba = color.to_rgb();
            let channel = |value: f32| {
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(rgba.r) + 0.7152 * channel(rgba.g) + 0.0722 * channel(rgba.b)
        };
        let (left, right) = (luminance(left), luminance(right));
        (left.max(right) + 0.05) / (left.min(right) + 0.05)
    }

    #[test]
    fn text_has_enough_contrast_in_every_palette() {
        let palettes =
            AppTheme::ALL.map(|theme| [false, true].map(|dark| Palette::new(theme, dark)));
        for palette in palettes.into_iter().flatten() {
            for (name, text, fill) in [
                ("ink/surface", palette.ink, palette.surface),
                ("ink/raised", palette.ink, palette.raised),
                ("muted/surface", palette.muted, palette.surface),
                ("muted/raised", palette.muted, palette.raised),
                ("gator", palette.gator_ink, palette.gator),
                ("placeholder/gator", palette.muted, palette.gator),
                ("select", palette.select_ink, palette.select),
                ("ink/hit", palette.ink, palette.hit),
                ("ink/stripe", palette.ink, palette.stripe),
                ("muted/stripe", palette.muted, palette.stripe),
                ("accent/surface", palette.accent, palette.surface),
                ("accent", palette.accent_ink, palette.accent),
                ("error", palette.error_ink, palette.error),
            ] {
                let ratio = contrast(text, fill);
                let theme = palette.theme.as_str();
                assert!(
                    ratio >= 4.5,
                    "{theme} {name} dark={} is {ratio:.2}",
                    palette.dark
                );
            }
        }
    }

    #[test]
    fn tag_hue_matches_the_other_front_ends() {
        // FNV-1a("a") = 0xe40c292c.
        assert_eq!(tag_hue("a"), (0xe40c_292c_u32 % 360) as f32 / 360.);
    }
}
