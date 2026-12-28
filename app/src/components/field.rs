//! A field of a form: its name, the control, and what is wrong with it.

use crate::{platform, theme::Shapes, ui::Ui};
use gpui::{div, prelude::*, rems, AnyElement, Div, Entity, FontWeight, MouseButton, SharedString};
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
        .when(platform::is_offscreen(), |input| {
            input.context_menu(|_, _, _| NativeMenu::new())
        });
    div()
        .w_full()
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .child(input)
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
    let wrong = field.wrong.clone();
    div()
        .flex()
        .flex_col()
        .gap(rems(0.2))
        .child(
            div()
                .flex()
                .items_baseline()
                .gap(rems(0.5))
                .text_size(rems(ui.size.small))
                .child(
                    div()
                        .font_weight(FontWeight::BOLD)
                        .text_color(if field.active {
                            palette.ink
                        } else {
                            palette.muted
                        })
                        .child(field.label),
                )
                .when(field.required, |label| {
                    label.child(div().text_color(palette.muted).child("required"))
                }),
        )
        .child(if framed {
            div()
                .px(rems(0.5))
                .min_h(rems(1.9))
                .flex()
                .items_center()
                .bg(palette.surface)
                .outlined(&palette)
                .when(field.active, |frame| frame.border_color(palette.accent))
                .when(wrong.is_some(), |frame| {
                    frame.border_color(palette.error_ink)
                })
                .child(control)
                .into_any_element()
        } else {
            control
        })
        .children(match wrong {
            Some(wrong) => Some(
                div()
                    .text_size(rems(ui.size.small))
                    .text_color(palette.error_ink)
                    .child(wrong),
            ),
            None => (!field.hint.is_empty()).then(|| {
                div()
                    .text_size(rems(ui.size.small))
                    .text_color(palette.muted)
                    .child(field.hint)
            }),
        })
}
