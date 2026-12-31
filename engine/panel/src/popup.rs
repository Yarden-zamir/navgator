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
    popup::{Board, Named, Popup, Side, Skin, Style},
    theme::{self, Color},
};
use std::{rc::Rc, time::Duration};

/// How long it takes to go.
const FADE: Duration = Duration::from_millis(140);
/// The height of the text at a size of 100, in points. The rest follows from it.
const TEXT: f32 = 19.;
const PILL: f32 = TEXT * 2.05;
const GAP: f32 = TEXT * 0.5;
/// Room for the shadow, on each side.
const ROOM: f32 = 30.;

/// The part of a screen that is free of the menu bar, the notch and the Dock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub wide: f32,
    pub high: f32,
    /// What the Dock takes of the lower edge. 0 for one that hides.
    pub dock: f32,
}

/// Where the window of the popup is in an [`Area`], as wide as that. It has
/// room for shadows, which can go over the edge.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Band {
    pub top: f32,
    pub high: f32,
    /// So far is the content from the side that it is at.
    side: f32,
    /// So many below each other have room.
    fit: usize,
}

impl Band {
    /// It stays in the area, whatever the user wants.
    pub fn new(style: &Style, area: Area) -> Self {
        let scale = style.scale();
        let (pill, gap, room) = (PILL * scale, GAP * scale, ROOM * scale);
        let fit = (((area.high + gap) / (pill + gap)) as usize).max(1);
        let lines = if style.stack { (style.most as usize).clamp(1, fit) } else { 1 };
        let content = pill * lines as f32 + gap * (lines - 1) as f32;
        let (side, edge) = style.offsets(area.dock);
        let free = (area.high - content).max(0.);
        let top = match style.place.sides().1 {
            Side::Start => edge.min(free),
            Side::Middle => free / 2.,
            Side::End => (free - edge).max(0.),
        };
        // One with all four modifiers still has room.
        let side = side.min((area.wide - pill * 7.).max(0.));
        let fit = if style.stack { fit } else { usize::MAX };
        Self { top: top - room, high: content + room * 2., side, fit }
    }
}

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
    fn get(name: Option<Named>, panel: &Palette) -> Self {
        name.map_or_else(|| Self::of(panel), |name| Self::own(Skin::of(name)))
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
    band: Band,
    leaves: bool,
    /// Dropping it stops the clock.
    clock: Option<Task<()>>,
    gone: Gone,
}

impl PopupView {
    pub fn new(gone: impl Fn(&mut Window) + 'static) -> Self {
        Self {
            board: Board::default(),
            band: Band::default(),
            leaves: false,
            clock: None,
            gone: Rc::new(gone),
        }
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    /// `anew` puts them in place of what is there.
    pub fn add(
        &mut self,
        popups: Vec<Popup>,
        anew: bool,
        band: Band,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if anew {
            self.board.clear();
        }
        self.band = band;
        for popup in popups {
            self.board.add(popup, band.fit);
        }
        let Some(style) = self.board.last().map(|last| last.style.clone()) else { return };
        self.leaves = false;
        self.clock = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(style.stay()).await;
            if style.fade && !platform::reduce_motion() {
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
fn one(popup: &Popup, count: usize, look: &Look, scale: f32) -> Div {
    let text = TEXT * scale;
    let cap = |sign: String| {
        div()
            .flex_none()
            .middle()
            .h(px(text * 1.45))
            .min_w(px(text * 1.45))
            .px(px(text * 0.35))
            .border(px(look.edge.min(1.) * scale))
            .border_color(look.cap_line)
            .rounded(px(look.cap_radius * scale))
            .bg(look.cap)
            .text_color(look.cap_ink)
            .font_family(MONO)
            .font_weight(FontWeight::BOLD)
            .text_size(px(text * 0.9))
            .child(sign)
    };
    let words = match look.upper {
        true => popup.text.to_uppercase(),
        false => popup.text.clone(),
    };
    let words = div()
        .min_w_0()
        .truncate()
        // As much air as the caps have, so that a single key is not too narrow.
        .px(px(text * 0.3))
        .text_size(px(if popup.note { text * 0.72 } else { text }))
        .when(popup.note, |words| words.opacity(0.8))
        .child(words);
    let shadow = look.shadow.iter().map(|shadow| BoxShadow {
        offset: shadow.offset.map(|by| by * scale),
        blur_radius: shadow.blur_radius * scale,
        ..shadow.clone()
    });
    div()
        .flex()
        .flex_none()
        .max_w_full()
        .items_center()
        .gap(px(text * 0.28))
        .h(px(PILL * scale))
        .px(px(text * 0.32))
        .border(px(look.edge * scale))
        .border_color(look.line)
        .rounded(px(look.radius * scale))
        .bg(look.fill)
        .shadow(shadow.collect())
        .text_color(look.ink)
        .font_family(look.font)
        .font_weight(FontWeight(look.weight))
        .whitespace_nowrap()
        .children(popup.signs.iter().cloned().map(cap))
        .when(!popup.text.is_empty(), |all| all.child(words))
        .when(count > 1 && !popup.note, |all| all.child(cap(format!("×{count}"))))
}

/// All that are there, the newest next to the edge or at the right.
fn all(board: &Board, style: &Style, band: Band, look: &Look) -> Div {
    let scale = style.scale();
    let shown = board.shown().iter().rev().map(|(popup, count)| one(popup, *count, look, scale));
    let (across, down) = style.place.sides();
    let page = div().size_full().overflow_hidden().flex().py(px(ROOM * scale));
    let page = match across {
        Side::Start => page.pl(px(band.side)),
        Side::Middle => page,
        Side::End => page.pr(px(band.side)),
    };
    if style.stack {
        // The first one here is the newest.
        let page = match down {
            Side::Start => page.flex_col(),
            Side::Middle => page.flex_col_reverse().justify_center(),
            Side::End => page.flex_col_reverse(),
        };
        let page = match across {
            Side::Start => page.items_start(),
            Side::Middle => page.items_center(),
            Side::End => page.items_end(),
        };
        return page.gap(px(GAP * scale)).children(shown);
    }
    // They go from the right to the left. What has no room goes to a next line,
    // and that is too far down to be seen.
    let page = page.flex_row_reverse().flex_wrap().items_start().content_start();
    let page = match across {
        Side::Start => page.justify_start(),
        Side::Middle => page.justify_center(),
        Side::End => page.justify_end(),
    };
    page.gap_x(px(GAP * scale)).gap_y(px(ROOM * 2. * scale)).children(shown)
}

impl Render for PopupView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let row = self.board.last().map(|last| {
            let look = Look::get(last.style.theme, &Ui::get(cx).palette);
            all(&self.board, &last.style, self.band, &look)
        });
        let row = row.map(|row| match self.leaves {
            true => row
                .with_animation("leaves", Animation::new(FADE), |row, done| row.opacity(1. - done))
                .into_any_element(),
            false => row.into_any_element(),
        });
        div().size_full().children(row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::popup::Place;

    const AREA: Area = Area { wide: 1000., high: 700., dock: 90. };

    /// Where the content begins and ends, from the top.
    fn at(style: &Style, area: Area) -> (f32, f32) {
        let (band, room) = (Band::new(style, area), ROOM * style.scale());
        ((band.top + room).round(), (band.top + band.high - room).round())
    }

    // spec: docs/specs/popup.md#4
    #[test]
    fn it_is_at_its_place_and_stays_on_the_screen() {
        let style = |place, offset| Style { place, offset, ..Style::default() };
        assert_eq!(at(&style(Place::Bottom, None), AREA), (577., 616.), "84 above the Dock");
        let hidden = Area { dock: 0., ..AREA };
        assert_eq!(at(&style(Place::Bottom, None), hidden).1, 540., "160 for one that hides");
        assert_eq!(at(&style(Place::TopLeft, None), AREA), (24., 63.));
        assert_eq!(at(&style(Place::Center, Some(500)), AREA), (331., 369.));
        assert_eq!(at(&style(Place::BottomRight, Some(0)), AREA).1, 700.);
        for place in [Place::Top, Place::Bottom, Place::Left] {
            for size in [50, 400] {
                for stack in [false, true] {
                    let style = Style { size, stack, most: 12, ..style(place, Some(2000)) };
                    let (top, bottom) = at(&style, AREA);
                    assert!(top >= 0. && bottom <= 700., "{style:?}: {top} to {bottom}");
                }
            }
        }
        let far = Band::new(&style(Place::TopRight, Some(2000)), AREA);
        assert!(far.side < 1000. - PILL * 6., "one still has room beside it");
    }

    // spec: docs/specs/popup.md#13
    #[test]
    fn a_stack_has_as_many_as_fit() {
        let style = Style { stack: true, most: 12, size: 400, ..Style::default() };
        assert_eq!(Band::new(&style, AREA).fit, 3);
        let low = Area { high: 20., ..AREA };
        assert_eq!(Band::new(&style, low).fit, 1);
        assert_eq!(Band::new(&Style::default(), low).fit, usize::MAX);
    }
}
