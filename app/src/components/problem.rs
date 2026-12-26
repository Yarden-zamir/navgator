//! A problem: what did not happen, why, and the ways out.

use super::{glyph, Button, Kind};
use crate::{
    theme::{Shapes, MONO},
    ui::{Does, Ui},
};
use gpui::{div, prelude::*, rems, App, Div, Window};
use navgator_core::{item::Item, problem::Problem};
use std::sync::Arc;

type Again = Box<dyn Fn(&mut Window, &mut App)>;

/// `about` is the item that the problem is about: its fixes run on it and on
/// nothing else. `again` runs what failed once more. It shows when that can
/// help.
pub fn problem_card(
    problem: &Problem,
    about: Option<&Arc<Item>>,
    again: Option<Again>,
    ui: &Ui,
) -> Div {
    let palette = &ui.palette;
    let fixes = problem.fixes.iter().enumerate().map(|(index, fix)| {
        let kind = if index == 0 {
            Kind::Primary
        } else {
            Kind::Plain
        };
        Button::of(Does::action(fix.clone(), about.cloned()), kind)
    });
    let again = again.filter(|_| problem.again);
    let ways_out = !problem.fixes.is_empty() || again.is_some();
    div()
        .flex()
        .items_start()
        .gap(rems(0.6))
        .p(rems(0.7))
        .bg(palette.error)
        .outlined(palette)
        .border_color(palette.error_ink.opacity(0.4))
        .text_color(palette.error_ink)
        .child(glyph("\u{f071}", ui))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(rems(0.3))
                .child(
                    div()
                        .font_weight(palette.strong())
                        .child(problem.title.clone()),
                )
                .children(problem.cause.clone().map(|cause| {
                    div()
                        .font_family(MONO)
                        .text_size(rems(ui.size.small))
                        .child(cause)
                }))
                .when(ways_out, |card| {
                    card.child(
                        div()
                            .pt(rems(0.3))
                            .flex()
                            .flex_wrap()
                            .gap(rems(0.5))
                            .children(fixes)
                            .children(again.map(|again| {
                                Button::new("again", "Try again", Kind::Plain)
                                    .on_click(move |_, window, cx| again(window, cx))
                            })),
                    )
                }),
        )
}
