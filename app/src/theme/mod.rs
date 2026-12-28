//! How everything looks: a theme of the core, ready to draw with. Views ask for
//! a color or a shape and never for the name of a theme.

mod frame;
mod shapes;

pub use frame::{dots, edge, eyes};
pub use shapes::{Presses, Shapes};

use crate::ui::Ui;
use gpui::{hsla, point, px, rgb, App, BoxShadow, FontWeight, Hsla, Pixels};
use gpui_component::ThemeMode;
pub use navgator_core::theme::{tag_hue as hue_of, FocusStyle, Shadow, MONO, SANS};
use navgator_core::{
    config::Mode,
    doc::Tone,
    theme::{Chrome, Color, Theme},
};
use std::{borrow::Cow, collections::BTreeSet, sync::Mutex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,

    /// The page behind the panes.
    pub canvas: Hsla,
    pub surface: Hsla,
    pub raised: Hsla,
    /// Every second row of the list.
    pub stripe: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    /// Lines inside a pane.
    pub hairline: Hsla,
    /// Borders of buttons and fields.
    pub line: Hsla,
    /// The bars around the panes.
    pub bar: Hsla,
    pub bar_ink: Hsla,
    pub select: Hsla,
    pub select_ink: Hsla,
    /// The band behind matched letters.
    pub hit: Hsla,
    pub accent: Hsla,
    pub accent_ink: Hsla,
    pub error: Hsla,
    pub error_ink: Hsla,
    pub wait: Hsla,
    /// The color of a hard shadow.
    pub shade: Hsla,

    /// Corner of a control in points.
    pub radius: f32,
    pub card_radius: f32,
    /// Width of borders in points.
    pub edge: f32,
    /// Width of the mark at the start of the selected row, in points.
    pub mark: f32,
    pub shadow: Shadow,
    pub shadow_offset: f32,
    pub focus: FocusStyle,
    /// The pane with the keyboard shows teeth below its header.
    pub teeth: bool,
    /// Panes are cards with a dotted page around them.
    pub cards: bool,
    /// One monospaced font for everything.
    pub mono: bool,
    pub sans: &'static str,
    pub strong: f32,
}

fn color(color: Color) -> Hsla {
    rgb(color.to_u32()).into()
}

/// gpui wants the name of a font for as long as the app lives. There are only
/// as many as the themes have.
fn font(name: &str) -> &'static str {
    static NAMES: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());
    let mut names = NAMES.lock().expect("no thread panics with the lock");
    if !names.contains(name) {
        names.insert(name.to_string().leak());
    }
    names.get(name).expect("it is there now")
}

impl Palette {
    pub fn get(cx: &App) -> Self {
        cx.global::<Ui>().palette
    }

    pub fn new(theme: &Theme, dark: bool) -> Self {
        let colors = theme.palette(dark);
        let shape = &theme.shape;
        Self {
            dark,
            canvas: color(colors.canvas),
            surface: color(colors.surface),
            raised: color(colors.raised),
            stripe: color(if shape.row_stripe { colors.stripe } else { colors.surface }),
            ink: color(colors.ink),
            muted: color(colors.muted),
            hairline: color(colors.hairline),
            line: color(colors.line),
            bar: color(colors.gator),
            bar_ink: color(colors.gator_ink),
            select: color(colors.select),
            select_ink: color(colors.select_ink),
            hit: color(colors.hit),
            accent: color(colors.accent),
            accent_ink: color(colors.accent_ink),
            error: color(colors.error),
            error_ink: color(colors.error_ink),
            wait: color(colors.wait),
            shade: color(colors.shadow),
            radius: shape.radius,
            card_radius: shape.card_radius,
            edge: shape.edge,
            mark: shape.row_edge,
            shadow: shape.shadow,
            shadow_offset: shape.shadow_offset,
            focus: shape.focus,
            teeth: shape.chrome == Chrome::Teeth,
            cards: shape.chrome == Chrome::Dots,
            mono: shape.sans == shape.mono,
            sans: font(&shape.sans),
            strong: f32::from(shape.strong_weight),
        }
    }

    /// The font of names, titles and buttons.
    pub fn sans(&self) -> &'static str {
        self.sans
    }

    /// The weight of titles.
    pub fn strong(&self) -> FontWeight {
        FontWeight(self.strong)
    }

    pub fn edge(&self) -> Pixels {
        px(self.edge)
    }

    /// The corner of a control.
    pub fn corner(&self) -> Pixels {
        px(self.radius)
    }

    pub fn card_corner(&self) -> Pixels {
        px(self.card_radius)
    }

    /// Quiet text in a row. On a `bright` one, the selection at full strength,
    /// it is quiet beside the other text there.
    pub fn quiet(&self, bright: bool) -> Hsla {
        if bright {
            self.select_ink.opacity(0.85)
        } else {
            self.muted
        }
    }

    pub fn hard_shadow(&self, offset: f32, color: Hsla) -> Vec<BoxShadow> {
        shadow(color, offset, offset, 0.)
    }

    /// The shadow under menus and dialogs.
    pub fn card_shadow(&self) -> Vec<BoxShadow> {
        match self.shadow {
            Shadow::None => Vec::new(),
            Shadow::Hard => self.hard_shadow(self.shadow_offset + 1., self.shade),
            Shadow::Soft => {
                let color = gpui::black().opacity(if self.dark { 0.45 } else { 0.16 });
                shadow(color, 0., 8., 28.)
            }
        }
    }

    /// A readable color of a hue, for icons and words.
    pub fn hue(&self, hue: f32) -> Hsla {
        let (strength, light) = if self.dark { (0.55, 0.74) } else { (0.6, 0.33) };
        hsla(hue, strength, light, 1.)
    }

    pub fn tone(&self, tone: Tone) -> Hsla {
        let degrees = match tone {
            Tone::Plain => return self.ink,
            Tone::Quiet => return self.muted,
            Tone::Accent => return self.accent,
            Tone::Bad | Tone::Red => return self.error_ink,
            Tone::Good | Tone::Green => 140.,
            Tone::Wait | Tone::Yellow => 42.,
            Tone::Orange => 24.,
            Tone::Cyan => 188.,
            Tone::Blue => 215.,
            Tone::Purple => 275.,
        };
        self.hue(degrees / 360.)
    }

    /// Bring the component library, which draws text fields and Markdown, in
    /// line with the theme.
    pub fn install(&self, cx: &mut App) {
        let mode = if self.dark { ThemeMode::Dark } else { ThemeMode::Light };
        gpui_component::Theme::change(mode, None, cx);
        let palette = *self;
        gpui_component::Theme::update(cx, move |theme| {
            theme.font_family = palette.sans().into();
            theme.mono_font_family = MONO.into();
            theme.radius = palette.corner();
            let colors = &mut theme.colors;
            colors.background = gpui::transparent_black();
            colors.foreground = palette.ink;
            colors.muted = palette.raised;
            colors.muted_foreground = palette.muted;
            colors.border = palette.hairline;
            colors.input = palette.line;
            colors.caret = palette.accent;
            colors.ring = palette.accent;
            colors.link = palette.accent;
            colors.link_hover = palette.accent;
            colors.selection = palette.accent.opacity(0.3);
            colors.primary = palette.accent;
            colors.primary_foreground = palette.accent_ink;
            colors.popover = palette.surface;
            colors.popover_foreground = palette.ink;
            colors.table_head = palette.raised;
            colors.table_head_foreground = palette.ink;
            colors.scrollbar_thumb = palette.muted.opacity(0.5);
            colors.scrollbar_thumb_hover = palette.muted;
        });
    }
}

fn shadow(color: Hsla, x: f32, y: f32, blur: f32) -> Vec<BoxShadow> {
    let (offset, blur_radius) = (point(px(x), px(y)), px(blur));
    vec![BoxShadow { color, offset, blur_radius, spread_radius: px(0.), inset: false }]
}

/// Light or dark, as the config and the system say.
pub fn is_dark(mode: Mode, cx: &App) -> bool {
    match mode {
        Mode::Light => false,
        Mode::Dark => true,
        Mode::Auto => matches!(
            cx.window_appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        ),
    }
}

pub fn load_fonts(cx: &App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        include_bytes!("../../assets/fonts/BricolageGrotesque-Regular.ttf").into(),
        include_bytes!("../../assets/fonts/BricolageGrotesque-Bold.ttf").into(),
        include_bytes!("../../assets/fonts/BricolageGrotesque-ExtraBold.ttf").into(),
        include_bytes!("../../assets/fonts/JetBrainsMonoNerdFontMono-Regular.ttf").into(),
        include_bytes!("../../assets/fonts/JetBrainsMonoNerdFontMono-Bold.ttf").into(),
    ];
    cx.text_system().add_fonts(fonts).expect("the bundled fonts load");
}
