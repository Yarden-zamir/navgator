//! The few words that every view is written with: how parts stand together,
//! how text looks, and the frames of controls and cards.

use super::{Palette, MONO};
use crate::ui::Ui;
use gpui::{
    prelude::*, rems, App, FontWeight, MouseButton, MouseDownEvent, Pixels, Point, Styled, Window,
};

pub trait Shapes: Styled + Sized {
    /// Parts side by side, with this much air between them in rems.
    fn across(self, gap: f32) -> Self {
        self.flex().items_center().gap(rems(gap))
    }

    /// Parts below each other.
    fn down(self, gap: f32) -> Self {
        self.flex().flex_col().gap(rems(gap))
    }

    /// Parts side by side, in as many lines as they need.
    fn wrap(self, gap: f32) -> Self {
        self.flex().flex_wrap().gap(rems(gap))
    }

    /// The parts stand in the middle, both ways.
    fn middle(self) -> Self {
        self.flex().items_center().justify_center()
    }

    /// Air inside: at the sides, then above and below.
    fn pad(self, x: f32, y: f32) -> Self {
        self.px(rems(x)).py(rems(y))
    }

    /// Takes the room that the others leave, and gets narrow before they do.
    fn rest(self) -> Self {
        self.flex_1().min_w_0()
    }

    /// Small text: times, tags, notes.
    fn small(self, ui: &Ui) -> Self {
        self.text_size(rems(ui.size.small))
    }

    /// Small text that stays in the background.
    fn quiet(self, ui: &Ui) -> Self {
        self.small(ui).text_color(ui.palette.muted)
    }

    fn bold(self) -> Self {
        self.font_weight(FontWeight::BOLD)
    }

    /// The font of paths, keys and code.
    fn code(self) -> Self {
        self.font_family(MONO)
    }

    /// Fills its parent from edge to edge, over what is there.
    fn cover(self) -> Self {
        self.absolute().inset_0()
    }

    /// The border and corner of a control.
    fn outlined(self, palette: &Palette) -> Self {
        self.border(palette.edge()).border_color(palette.line).rounded(palette.corner())
    }

    /// A surface above the page.
    fn card(self, palette: &Palette) -> Self {
        self.border(palette.edge())
            .border_color(palette.line)
            .rounded(palette.card_corner())
            .bg(palette.surface)
            .shadow(palette.card_shadow())
    }
}

impl<T: Styled> Shapes for T {}

pub trait Presses: InteractiveElement + Sized {
    /// The right button was pressed on this, and on nothing below it.
    fn on_right(self, press: impl Fn(&Point<Pixels>, &mut Window, &mut App) + 'static) -> Self {
        self.on_mouse_down(MouseButton::Right, move |event: &MouseDownEvent, window, cx| {
            cx.stop_propagation();
            press(&event.position, window, cx);
        })
    }
}

impl<T: InteractiveElement> Presses for T {}
