//! A theme as a small page, to pick it from others.

use crate::{
    theme::{dots, Palette, Shapes},
    ui::Ui,
};
use gpui::{div, prelude::*, px, rems, transparent_black, CursorStyle, Div};
use navgator_core::theme::Theme;

/// `on` marks the chosen one. A `big` one has room around it.
pub fn theme_tile(theme: &Theme, on: bool, big: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    let (width, inside, gap) = if big { (11.6, 0.4, 0.35) } else { (8.3, 0.14, 0.25) };
    let name = div()
        .when(!big, |name| name.truncate().text_size(rems(ui.size.small + 0.04)))
        .when(big || on, |name| name.font_weight(palette.strong()))
        .child(theme.name.clone());
    div()
        .w(rems(width))
        .p(rems(inside))
        .down(gap)
        .border_2()
        .border_color(if on { palette.accent } else { transparent_black() })
        .rounded(palette.card_corner())
        .cursor(CursorStyle::PointingHand)
        .when(big && !on, |tile| tile.hover(move |style| style.bg(palette.raised)))
        .child(sample(&Palette::new(theme, palette.dark)))
        .child(name)
}

/// A small page in the colors and shapes of a theme.
fn sample(palette: &Palette) -> Div {
    let row = |name: &'static str| div().relative().pad(0.5, 0.1).truncate().child(name);
    let mark = div().absolute().left_0().top_0().bottom_0().w(px(palette.mark.min(4.)));
    let selected = row("lantern").bg(palette.select).text_color(palette.select_ink);
    let words = div()
        .pad(0.5, 0.2)
        .flex()
        .gap(rems(0.4))
        .child(div().text_color(palette.accent).child("accent"))
        .child(div().text_color(palette.muted).child("quiet"));
    let card = div()
        .relative()
        .outlined(palette)
        .bg(palette.surface)
        .when(palette.cards, |card| {
            card.shadow(palette.hard_shadow(palette.shadow_offset, palette.shade))
        })
        .overflow_hidden()
        .child(row("ferry-times"))
        .child(selected.child(mark.bg(palette.accent)))
        .child(row("tidepool").bg(palette.stripe))
        .child(words);
    div()
        .relative()
        .overflow_hidden()
        .p(rems(0.5))
        .bg(palette.canvas)
        .border_1()
        .border_color(palette.line)
        .rounded(palette.corner())
        .font_family(palette.sans())
        .text_color(palette.ink)
        .text_size(rems(0.8))
        .when(palette.cards, |page| page.child(dots(*palette).cover()))
        .child(card)
}
