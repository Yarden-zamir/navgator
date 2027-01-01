//! The frame of a row in a list or a menu.

use crate::{theme::Shapes, ui::Ui};
use gpui::{
    canvas, div, prelude::*, px, rems, App, Bounds, Div, ElementId, Hsla, Pixels, ScrollHandle,
    Stateful, Window,
};
use std::{cell::Cell, rc::Rc};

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

/// Lies over a part of something that scrolls, and brings it into sight once
/// `wanted`. Only the layout knows where it is. So many rems of what is next to
/// it show too.
pub fn into_sight(wanted: Rc<Cell<bool>>, scroll: ScrollHandle, more: f32) -> impl IntoElement {
    let bring = move |part: Bounds<Pixels>, window: &mut Window, _: &mut App| {
        if !wanted.take() {
            return;
        }
        let (view, more) = (scroll.bounds(), window.rem_size() * more);
        let fits = part.size.height + more <= view.size.height;
        let more = if fits { more.min((view.size.height - part.size.height) / 2.) } else { more };
        let by = if !fits || part.top() - more < view.top() {
            view.top() - part.top() + more
        } else if part.bottom() + more > view.bottom() {
            view.bottom() - part.bottom() - more
        } else {
            return;
        };
        let mut offset = scroll.offset();
        offset.y = (offset.y + by).clamp(-scroll.max_offset().y, px(0.));
        scroll.set_offset(offset);
        window.refresh();
    };
    canvas(bring, |_, _, _, _| {}).cover()
}
