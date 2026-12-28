//! The frame of a row in a list or a menu.

use crate::{theme::Shapes, ui::Ui};
use gpui::{div, prelude::*, px, rems, Div, ElementId, Hsla, Stateful};

/// `strong` is false while another pane has the keyboard: the eye must never
/// find two bright selections.
pub fn row(id: impl Into<ElementId>, selected: bool, strong: bool, ui: &Ui) -> Stateful<Div> {
    let palette = ui.palette;
    still_row(id, ui)
        .relative()
        .w_full()
        .cursor_pointer()
        .map(|row| match (selected, strong) {
            (true, true) => row
                .bg(palette.select)
                .text_color(palette.select_ink)
                .when(palette.cards, Shapes::bold),
            (true, false) => row.bg(palette.raised).text_color(palette.ink),
            (false, _) => row.text_color(palette.ink).hover(move |style| style.bg(palette.raised)),
        })
        .when(selected && palette.mark > 0., |row| {
            row.child(match strong {
                true => mark(palette.mark, palette.accent),
                false => mark(2., palette.line),
            })
        })
}

/// A row that leads nowhere looks the same, but does not answer the pointer.
pub fn still_row(id: impl Into<ElementId>, ui: &Ui) -> Stateful<Div> {
    let size = ui.size;
    div()
        .id(id)
        .flex_none()
        .h(rems(size.row))
        .across(size.gap)
        .px(rems(size.side))
        .text_size(rems(size.text))
}

/// The line at the start of what is selected.
pub fn mark(width: f32, color: Hsla) -> Div {
    div().absolute().left_0().top_0().bottom_0().w(px(width)).bg(color)
}
