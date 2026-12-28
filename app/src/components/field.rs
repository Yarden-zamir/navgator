//! A field of a form: its name, the control, and what is wrong with it.

use crate::{
    platform,
    theme::{Presses, Shapes},
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, Div, Entity, SharedString};
use gpui_component::{
    input::{Input, InputState},
    native_menu::NativeMenu,
};

/// A bare text field, for a place that draws its own border.
/// The right button opens the menu of the system for text, and no other one.
pub fn input(state: &Entity<InputState>) -> Div {
    let input = Input::new(state)
        .appearance(false)
        .bordered(false)
        .focus_bordered(false)
        .px_0()
        // Nobody could close it in a test, and it would show on the screen.
        .when(platform::is_offscreen(), |input| input.context_menu(|_, _, _| NativeMenu::new()));
    div().w_full().on_right(|_, _, _| {}).child(input)
}

#[derive(Default)]
pub struct Field {
    pub label: SharedString,
    pub hint: SharedString,
    pub wrong: Option<SharedString>,
    pub required: bool,
    pub active: bool,
}

/// `control` sits in the frame of the field when `framed`.
pub fn field(field: Field, control: AnyElement, framed: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    let frame = match field.active {
        _ if field.wrong.is_some() => palette.error_ink,
        true => palette.accent,
        false => palette.line,
    };
    let ink = if field.active { palette.ink } else { palette.muted };
    let label = div()
        .flex()
        .items_baseline()
        .gap(rems(0.5))
        .small(ui)
        .child(div().bold().text_color(ink).child(field.label))
        .when(field.required, |label| {
            label.child(div().text_color(palette.muted).child("required"))
        });
    let control = match framed {
        true => div()
            .px(rems(0.5))
            .min_h(rems(1.9))
            .flex()
            .items_center()
            .bg(palette.surface)
            .outlined(&palette)
            .border_color(frame)
            .child(control)
            .into_any_element(),
        false => control,
    };
    let below = match field.wrong {
        Some(wrong) => Some(wrong_text(wrong, ui)),
        None => (!field.hint.is_empty()).then(|| div().quiet(ui).child(field.hint)),
    };
    div().down(0.2).child(label).child(control).children(below)
}

/// Why something was not taken, below it.
pub fn wrong_text(why: SharedString, ui: &Ui) -> Div {
    div().small(ui).text_color(ui.palette.error_ink).child(why)
}
