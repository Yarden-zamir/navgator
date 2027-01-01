//! A problem: what did not happen, why, and the ways out.

use super::{glyph, ring, Button, Kind};
use crate::{
    theme::Shapes,
    ui::{Does, Ui},
};
use gpui::{div, prelude::*, rems, App, Div, Window};
use navgator_core::{command::Command, item::Item, problem::Problem};
use std::sync::Arc;

type Again = Box<dyn Fn(&mut Window, &mut App)>;

/// `about` is the item that the problem is about: its fixes run on it and on
/// nothing else. In a dialog, Enter presses the way out at `at`. `again` runs what failed once more. It shows when that can
/// help.
pub fn problem_card(
    problem: &Problem,
    about: Option<&Arc<Item>>,
    again: Option<Again>,
    at: Option<usize>,
    ui: &Ui,
) -> Div {
    let palette = &ui.palette;
    let mut ways_out = problem
        .fixes
        .iter()
        .enumerate()
        .map(|(index, fix)| {
            let kind = if index == 0 { Kind::Primary } else { Kind::Plain };
            Button::of(Does::action(fix.clone(), about.cloned()), kind)
        })
        .collect::<Vec<_>>();
    ways_out.extend(again.filter(|_| problem.again).map(|again| {
        Button::new("again", "Try again", Kind::Plain)
            .on_click(move |_, window, cx| again(window, cx))
    }));
    // The light is only there where the keyboard can go to another one.
    let several = ways_out.len() > 1;
    let ways_out = ways_out.into_iter().enumerate().map(|(index, way)| {
        let here = at == Some(index);
        ring(way.pressed_by(here.then_some(Command::MenuPick)), here && several, ui)
    });
    let ways_out = ways_out.collect::<Vec<_>>();
    let cause = problem.cause.clone();
    let texts = div()
        .rest()
        .down(0.3)
        .child(div().font_weight(palette.strong()).child(problem.title.clone()))
        .children(cause.map(|cause| div().code().small(ui).child(cause)))
        .when(!ways_out.is_empty(), |card| {
            card.child(div().pt(rems(0.3)).flex().flex_wrap().gap(rems(0.2)).children(ways_out))
        });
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
        .child(texts)
}
