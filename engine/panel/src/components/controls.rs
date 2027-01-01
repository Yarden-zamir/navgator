//! What a value is set with: a switch, a few values side by side, a number with
//! its steps, and a key.

use super::{keycap, Button, Kind};
use crate::{theme::Shapes, ui::Ui};
use gpui::{
    div, prelude::*, px, rems, AnyElement, App, ClickEvent, CursorStyle, Div, ElementId,
    SharedString, Window,
};
use navgator_core::command::Chord;
use std::rc::Rc;

/// A click on a part of something that has clicks of its own.
pub fn click(
    does: impl Fn(&mut Window, &mut App) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        cx.stop_propagation();
        does(window, cx);
    }
}

/// A few values side by side. `pick` gets the place of another one.
pub fn segments(
    id: usize,
    labels: &[SharedString],
    now: Option<usize>,
    wide: Option<f32>,
    ui: &Ui,
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let palette = ui.palette;
    let pick = Rc::new(pick);
    let part = |(index, label): (usize, &SharedString)| {
        let (pick, on) = (Rc::clone(&pick), Some(index) == now);
        div()
            .id((SharedString::from(format!("segment-{id}")), index))
            .h(rems(1.7))
            .px(rems(0.65))
            .flex()
            .items_center()
            .text_size(rems(ui.size.small + 0.04))
            .border(palette.edge())
            .border_color(palette.line)
            .when(index > 0, |part| part.ml(-palette.edge()))
            .when(index == 0, |part| part.rounded_l(palette.corner()))
            .when(index + 1 == labels.len(), |part| part.rounded_r(palette.corner()))
            .cursor(CursorStyle::PointingHand)
            .when_some(wide, |part, wide| part.w(rems(wide)).justify_center())
            .map(|part| match on {
                true => part.bg(palette.select).text_color(palette.select_ink).bold(),
                false => part.hover(move |style| style.bg(palette.raised)),
            })
            .child(label.clone())
            .on_click(click(move |window, cx| {
                if !on {
                    pick(index, window, cx);
                }
            }))
    };
    // In a narrow pane they go on below, in place of being cut off.
    let parts = labels.iter().enumerate().map(part);
    div().flex().flex_wrap().gap_y(rems(0.2)).children(parts).into_any_element()
}

/// On or off, readable without colors: the knob moves and the track fills.
pub fn switch(on: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    let round = |size: f32| px(if palette.mono { 0. } else { size * ui.rem });
    let (track, knob) = match on {
        true => (palette.accent, palette.accent_ink),
        false => (palette.surface, palette.muted),
    };
    div()
        .across(0.)
        .flex_none()
        .w(rems(2.1))
        .h(rems(1.15))
        .p(rems(0.13))
        .when(on, |track| track.justify_end())
        .rounded(round(0.6))
        .border(palette.edge())
        .border_color(if on && !palette.cards { palette.accent } else { palette.line })
        .bg(track)
        .cursor(CursorStyle::PointingHand)
        .child(div().size(rems(0.68)).rounded(round(0.4)).bg(knob))
}

/// A number with a step to each side. `wide` is the least room for the number.
pub fn stepper(
    at: usize,
    now: impl Into<SharedString>,
    wide: f32,
    less: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    more: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    let button = |name: &str, sign| Button::new(format!("{name}-{at}"), sign, Kind::Plain);
    div()
        .across(0.3)
        .child(button("less", "−").on_click(less))
        .child(div().min_w(rems(wide)).middle().child(now.into()))
        .child(button("more", "+").on_click(more))
}

/// A key that something has, with a way to let it go.
pub fn held_key<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    chord: &Chord,
    drop: Option<(ElementId, F)>,
    ui: &Ui,
) -> Div {
    held(keycap(chord, false, ui), drop, ui)
}

/// One of a list, with a way to let it go.
pub fn held<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    one: Div,
    drop: Option<(ElementId, F)>,
    ui: &Ui,
) -> Div {
    let palette = ui.palette;
    let drop = drop.map(|(id, drop)| {
        div()
            .id(id)
            .px(rems(0.2))
            .text_color(palette.muted)
            .cursor(CursorStyle::PointingHand)
            .hover(move |style| style.text_color(palette.error_ink))
            .child("×")
            .on_click(drop)
    });
    div().across(0.).child(one).children(drop)
}

/// A frame around the one of several that the keyboard is at. Nothing moves when
/// it comes or goes.
pub fn ring(control: impl IntoElement, on: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    div()
        .p(rems(0.1))
        .border_2()
        .rounded(palette.corner())
        .border_color(if on { palette.accent } else { gpui::transparent_black() })
        .child(control)
}
