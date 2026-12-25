//! Colors, fonts and the painted parts of the frame.
//!
//! The style is quiet: neutral surfaces, thin lines and one green. The gator
//! shows only in the frame, as two small eyes and a faint edge of teeth, so
//! nothing competes with the data.

use gpui::{
    canvas, fill, point, px, rems, rgb, App, Bounds, BoxShadow, Hsla, IntoElement, PathBuilder,
    Pixels, Styled, Window,
};
use gpui_component::{Theme, ThemeMode};
use navgator::{appearance::ghostty_font_size, engine::Settings, model::ThemeColors};
use std::{borrow::Cow, sync::OnceLock};

pub const SANS: &str = "Bricolage Grotesque";
pub const MONO: &str = "JetBrainsMono Nerd Font Mono";

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub dark: bool,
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
    pub fn light() -> Self {
        Self {
            dark: false,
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

    pub fn dark() -> Self {
        Self {
            dark: true,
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

    /// The palette for the `ui.theme` config value, which gator already
    /// resolved against the system appearance.
    pub fn for_theme(colors: &ThemeColors) -> Self {
        if colors.text == ThemeColors::dark().text {
            Self::dark()
        } else {
            Self::light()
        }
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
            theme.font_family = SANS.into();
            theme.mono_font_family = MONO.into();
            theme.radius = px(4.);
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

pub trait Quiet: Styled + Sized {
    /// Thin border and small radius.
    fn outlined(self, palette: &Palette) -> Self {
        self.border_1().border_color(palette.line).rounded(px(6.))
    }

    /// A surface above the page.
    fn card(self, palette: &Palette) -> Self {
        self.border_1()
            .border_color(palette.line)
            .rounded(px(10.))
            .bg(palette.surface)
            .shadow(soft_shadow(palette))
    }

    /// Small section label.
    fn label(self, palette: &Palette) -> Self {
        self.text_size(rems(0.74)).text_color(palette.muted)
    }
}

impl<T: Styled> Quiet for T {}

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
            for index in 0..2 {
                let center = point(
                    bounds.left() + radius + radius * 2.4 * index as f32,
                    bounds.top() + radius,
                );
                if busy {
                    let lid = Bounds::centered_at(center, gpui::size(radius * 1.6, px(2.)));
                    window.paint_quad(fill(lid, palette.accent).corner_radii(px(1.)));
                    continue;
                }
                let ball = Bounds::centered_at(center, gpui::size(radius * 2., radius * 2.));
                window.paint_quad(fill(ball, palette.accent).corner_radii(radius));
                let travel = radius * 0.7;
                let pupil = point(
                    center.x,
                    center.y - travel / 2. + travel * look.clamp(0., 1.),
                );
                window.paint_quad(
                    fill(
                        Bounds::centered_at(pupil, gpui::size(radius * 0.42, radius * 0.95)),
                        palette.accent_ink,
                    )
                    .corner_radii(radius * 0.21),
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
    fn text_has_enough_contrast_in_both_palettes() {
        for palette in [Palette::light(), Palette::dark()] {
            for (name, text, fill) in [
                ("ink/surface", palette.ink, palette.surface),
                ("ink/raised", palette.ink, palette.raised),
                ("muted/surface", palette.muted, palette.surface),
                ("muted/raised", palette.muted, palette.raised),
                ("gator", palette.gator_ink, palette.gator),
                ("placeholder/gator", palette.muted, palette.gator),
                ("select", palette.select_ink, palette.select),
                ("ink/hit", palette.ink, palette.hit),
                ("accent", palette.accent_ink, palette.accent),
                ("error", palette.error_ink, palette.error),
            ] {
                let ratio = contrast(text, fill);
                assert!(ratio >= 4.5, "{name} dark={} is {ratio:.2}", palette.dark);
            }
        }
    }

    #[test]
    fn tag_hue_matches_the_other_front_ends() {
        // FNV-1a("a") = 0xe40c292c.
        assert_eq!(tag_hue("a"), (0xe40c_292c_u32 % 360) as f32 / 360.);
    }
}
