//! The frame of a row in a list or a menu.

use crate::ui::Ui;
use gpui::{div, prelude::*, px, rems, CursorStyle, Div, ElementId, FontWeight, Stateful};

/// `strong` is false while another pane has the keyboard: the eye must never
/// find two bright selections.
pub fn row(id: impl Into<ElementId>, selected: bool, strong: bool, ui: &Ui) -> Stateful<Div> {
    let palette = ui.palette;
    let size = ui.size;
    div()
        .id(id)
        .relative()
        .flex_none()
        .w_full()
        .h(rems(size.row))
        .flex()
        .items_center()
        .gap(rems(size.gap))
        .px(rems(size.side))
        .text_size(rems(size.text))
        .cursor(CursorStyle::PointingHand)
        .map(|row| match (selected, strong) {
            (true, true) => row
                .bg(palette.select)
                .text_color(palette.select_ink)
                .when(palette.cards, |row| row.font_weight(FontWeight::BOLD)),
            (true, false) => row.bg(palette.raised).text_color(palette.ink),
            (false, _) => row
                .text_color(palette.ink)
                .hover(move |style| style.bg(palette.raised)),
        })
        .when(selected && palette.mark > 0., |row| {
            row.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(px(if strong { palette.mark } else { 2. }))
                    .bg(if strong { palette.accent } else { palette.line }),
            )
        })
}
