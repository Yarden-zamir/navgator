//! A field of a form: its name, the control, and what is wrong with it.

use super::mark;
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

/// In rems. Longer lines are hard to read, and a control at the far end is hard to find.
const WIDEST: f32 = 42.;
const SHORT: f32 = 14.;
/// How far the light behind the field with the keyboard reaches past it.
const AROUND: f32 = 0.5;

#[derive(Default)]
pub struct Field {
    pub label: SharedString,
    pub hint: SharedString,
    pub wrong: Option<SharedString>,
    pub required: bool,
    pub active: bool,
    /// What stands over the control.
    pub above: Option<Div>,
    /// A number needs no whole line.
    pub short: bool,
}

impl Field {
    /// The name, and below it what it is about. The hint stays while something
    /// is wrong: that is when somebody reads it.
    fn words(&self, ui: &Ui) -> Div {
        let muted = ui.palette.muted;
        let named = !self.label.is_empty() || self.required;
        let label = div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x(rems(0.5))
            .small(ui)
            .child(div().text_size(rems(ui.size.small + 0.08)).bold().child(self.label.clone()))
            .when(self.required, |label| label.child(div().text_color(muted).child("required")));
        let hint = (!self.hint.is_empty()).then(|| div().quiet(ui).child(self.hint.clone()));
        div().min_w_0().down(0.05).children(named.then_some(label)).children(hint)
    }

    fn wrong(&self, ui: &Ui) -> Option<Div> {
        self.wrong.clone().map(|wrong| wrong_text(wrong, ui))
    }

    /// The field with the keyboard looks like a selected row, whatever its
    /// control is. Nothing moves when the keyboard comes or goes.
    fn place(&self, ui: &Ui) -> Div {
        let palette = ui.palette;
        div()
            .relative()
            .mx(rems(-AROUND))
            .my(rems(-0.15))
            .pad(AROUND, 0.3)
            .rounded(palette.corner())
            .when(self.active, |place| {
                place.bg(palette.raised).child(mark(palette.mark.clamp(2., 4.), palette.accent))
            })
    }
}

/// From the top: the name, the hint, the control, what is wrong with it. It is
/// the same for each control. `control` sits in a frame when `framed`.
pub fn field(mut field: Field, control: AnyElement, framed: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    let above = field.above.take();
    let frame = match field.active {
        _ if field.wrong.is_some() => palette.error_ink,
        true => palette.accent,
        false => palette.line,
    };
    let control = match framed {
        true => div()
            .px(rems(0.5))
            .min_h(rems(1.9))
            .flex()
            .items_center()
            .bg(palette.surface)
            .outlined(&palette)
            .border_color(frame)
            .when(field.short, |control| control.max_w(rems(SHORT)))
            .child(control)
            .into_any_element(),
        false => control,
    };
    let parts =
        div().max_w(rems(WIDEST)).down(0.3).child(field.words(ui)).children(above).child(control);
    field.place(ui).down(0.3).child(parts.children(field.wrong(ui)))
}

/// The same for a control that is small enough to stand before its name.
pub fn field_beside(field: Field, control: impl IntoElement, ui: &Ui) -> Div {
    let words = div().rest().down(0.3).child(field.words(ui)).children(field.wrong(ui));
    let parts = div().max_w(rems(WIDEST)).flex().items_start().gap(rems(0.6));
    field.place(ui).child(parts.child(control).child(words))
}

/// Why something was not taken, below it.
pub fn wrong_text(why: SharedString, ui: &Ui) -> Div {
    div().small(ui).text_color(ui.palette.error_ink).child(why)
}
