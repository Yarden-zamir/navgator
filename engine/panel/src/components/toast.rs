//! A short message that goes away by itself.

use super::glyph;
use crate::{theme::Shapes, ui::Ui};
use gpui::{div, prelude::*, relative, rems, Div, SharedString, Stateful};

pub fn toast(text: impl Into<SharedString>, bad: bool, ui: &Ui) -> Stateful<Div> {
    let palette = &ui.palette;
    let (fill, ink, sign) = match bad {
        true => (palette.error, palette.error_ink, "\u{f071}"),
        false => (palette.surface, palette.ink, "\u{f00c}"),
    };
    div()
        .id("toast")
        .card(palette)
        .bg(fill)
        .text_color(ink)
        .max_w(relative(0.8))
        .pad(0.8, 0.35)
        .across(0.5)
        .text_size(rems(ui.size.small + 0.06))
        .child(glyph(sign, ui))
        .child(div().min_w_0().child(text.into()))
}
