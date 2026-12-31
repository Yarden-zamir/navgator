//! A few words over all apps: what is in [`Board`], drawn. The window around it
//! is a matter of the platform.

// spec: docs/specs/popup.md

use crate::{
    platform,
    theme::{Palette, Shadow, Shapes, MONO},
    ui::Ui,
};
use gpui::{
    div, point, prelude::*, px, rgb, Animation, AnimationExt, BoxShadow, Context, Div, FontWeight,
    Hsla, IntoElement, Task, Window,
};
use navgator_core::{
    popup::{Board, Popup, Skin},
    theme::{self, Color},
};
use std::{rc::Rc, time::Duration};

/// How long it takes to go.
const FADE: Duration = Duration::from_millis(140);
/// The height of the text, in points. The rest follows from it.
const TEXT: f32 = 19.;
/// Room for the shadow, on each side.
const ROOM: f32 = 30.;
/// The window is that high.
pub const HEIGHT: f32 = 100.;

/// A [`Skin`] in the colors of gpui.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    fill: Hsla,
    ink: Hsla,
    line: Hsla,
    cap: Hsla,
    cap_ink: Hsla,
    cap_line: Hsla,
    edge: f32,
    radius: f32,
    cap_radius: f32,
    upper: bool,
    weight: f32,
    font: &'static str,
    shadow: Vec<BoxShadow>,
}

impl Look {
    /// The one with this name, else that of the panel.
    fn get(name: &str, panel: &Palette) -> Self {
        if let Some(skin) = Skin::named(name) {
            return Self::own(&skin);
        }
        match theme::find(name) {
            Some(theme) => Self::of(&Palette::new(&theme, panel.dark)),
            None => Self::of(panel),
        }
    }

    fn own(skin: &Skin) -> Self {
        let color = |color: Color| Hsla::from(rgb(color.to_u32()));
        let strength = if skin.blur > 0. { 0.35 } else { 1. };
        Self {
            fill: color(skin.fill),
            ink: color(skin.ink),
            line: color(skin.line),
            cap: color(skin.cap),
            cap_ink: color(skin.cap_ink),
            cap_line: color(skin.cap_line),
            edge: skin.edge,
            radius: skin.radius,
            cap_radius: skin.cap_radius,
            upper: skin.upper,
            weight: f32::from(skin.weight),
            font: theme::SANS,
            shadow: shadow(color(skin.shadow).opacity(strength), skin.offset, skin.blur),
        }
    }

    fn of(palette: &Palette) -> Self {
        Self {
            fill: palette.surface,
            ink: palette.ink,
            line: palette.line,
            cap: palette.select,
            cap_ink: palette.select_ink,
            cap_line: palette.line,
            edge: palette.edge,
            radius: palette.card_radius,
            cap_radius: palette.radius,
            upper: false,
            weight: palette.strong,
            font: palette.sans(),
            shadow: match palette.shadow {
                Shadow::Hard => shadow(palette.shade, palette.shadow_offset, 0.),
                Shadow::Soft => shadow(gpui::black().opacity(0.35), 2., 10.),
                Shadow::None => Vec::new(),
            },
        }
    }
}

fn shadow(color: Hsla, offset: f32, blur: f32) -> Vec<BoxShadow> {
    let (offset, blur_radius) = (point(px(offset), px(offset)), px(blur));
    vec![BoxShadow { color, offset, blur_radius, spread_radius: px(0.), inset: false }]
}

/// Takes the window off the screen.
type Gone = Rc<dyn Fn(&mut Window)>;

pub struct PopupView {
    board: Board,
    leaves: bool,
    /// Dropping it stops the clock.
    clock: Option<Task<()>>,
    gone: Gone,
}

impl PopupView {
    pub fn new(gone: impl Fn(&mut Window) + 'static) -> Self {
        Self { board: Board::default(), leaves: false, clock: None, gone: Rc::new(gone) }
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn add(&mut self, popup: Popup, window: &mut Window, cx: &mut Context<Self>) {
        let stay = popup.stay;
        self.board.add(popup);
        self.leaves = false;
        self.clock = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(stay).await;
            if !platform::reduce_motion() {
                // Without the view there is nothing to take away.
                let _ = this.update(cx, |this, cx| {
                    this.leaves = true;
                    cx.notify();
                });
                cx.background_executor().timer(FADE).await;
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.board.clear();
                this.leaves = false;
                (this.gone)(window);
                cx.notify();
            });
        }));
        cx.notify();
    }
}

/// One thing: its signs, its text, and how often it came.
fn one(popup: &Popup, count: usize, look: &Look) -> Div {
    let cap = |text: String| {
        div()
            .flex_none()
            .middle()
            .h(px(TEXT * 1.45))
            .min_w(px(TEXT * 1.45))
            .px(px(TEXT * 0.35))
            .border(px(look.edge.min(1.)))
            .border_color(look.cap_line)
            .rounded(px(look.cap_radius))
            .bg(look.cap)
            .text_color(look.cap_ink)
            .font_family(MONO)
            .font_weight(FontWeight::BOLD)
            .text_size(px(TEXT * 0.9))
            .child(text)
    };
    let text = match look.upper {
        true => popup.text.to_uppercase(),
        false => popup.text.clone(),
    };
    let text = div()
        .min_w_0()
        .max_w(px(420.))
        .truncate()
        // As much air as the caps have, so that a single key is not too narrow.
        .px(px(TEXT * 0.3))
        .text_size(px(if popup.note { TEXT * 0.72 } else { TEXT }))
        .when(popup.note, |text| text.opacity(0.8))
        .child(text);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(TEXT * 0.28))
        .h(px(TEXT * 2.05))
        .px(px(TEXT * 0.32))
        .border(px(look.edge))
        .border_color(look.line)
        .rounded(px(look.radius))
        .bg(look.fill)
        .shadow(look.shadow.clone())
        .text_color(look.ink)
        .font_family(look.font)
        .font_weight(FontWeight(look.weight))
        .whitespace_nowrap()
        .children(popup.signs.iter().cloned().map(cap))
        .when(!popup.text.is_empty(), |all| all.child(text))
        .when(count > 1 && !popup.note, |all| all.child(cap(format!("×{count}"))))
}

impl Render for PopupView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = self.board.last().map(|last| Look::get(&last.look, &Ui::get(cx).palette));
        let row = look.map(|look| {
            let all = self.board.shown().iter().map(|(popup, count)| one(popup, *count, &look));
            div().flex().gap(px(TEXT * 0.5)).children(all).into_any_element()
        });
        let row = row.map(|row| match self.leaves {
            true => div()
                .child(row)
                .with_animation("leaves", Animation::new(FADE), |row, done| row.opacity(1. - done))
                .into_any_element(),
            false => row,
        });
        div().size_full().flex().items_end().justify_center().pb(px(ROOM)).children(row)
    }
}
