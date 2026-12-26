//! A card above the app.

use super::{Button, Kind};
use crate::{
    theme::{Shapes, MONO},
    ui::Ui,
};
use gpui::{div, prelude::*, relative, rems, AnyElement, App, IntoElement, SharedString, Window};
use navgator_core::command::Command;

/// Dims what is below and keeps the pointer away from it, also from a web
/// page in the preview. A click next to the card goes back.
pub fn scrim(card: impl IntoElement, ui: &Ui) -> impl IntoElement {
    div()
        .id("scrim")
        .absolute()
        .inset_0()
        .occlude()
        .bg(gpui::black().opacity(if ui.palette.dark { 0.45 } else { 0.2 }))
        .flex()
        .justify_center()
        .items_start()
        .pt(relative(0.11))
        .on_click(|_, window, cx| Ui::run(&Command::Back.into(), window, cx))
        .child(card)
}

#[derive(IntoElement)]
pub struct Dialog {
    title: SharedString,
    note: SharedString,
    width: f32,
    bad: bool,
    body: Vec<AnyElement>,
    footer: Vec<AnyElement>,
}

impl Dialog {
    pub fn new(title: impl Into<SharedString>, width: f32) -> Self {
        Self {
            title: title.into(),
            note: SharedString::default(),
            width,
            bad: false,
            body: Vec::new(),
            footer: Vec::new(),
        }
    }

    /// Quiet text beside the title, such as a path.
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = note.into();
        self
    }

    /// Something went wrong.
    pub fn bad(mut self, bad: bool) -> Self {
        self.bad = bad;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.body.push(child.into_any_element());
        self
    }

    pub fn footer(mut self, child: impl IntoElement) -> Self {
        self.footer.push(child.into_any_element());
        self
    }
}

impl RenderOnce for Dialog {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = Ui::get(cx);
        let palette = ui.palette;
        let (fill, ink) = if self.bad {
            (palette.error, palette.error_ink)
        } else {
            (palette.bar, palette.bar_ink)
        };
        let corner = palette.card_corner() - palette.edge();
        div()
            .id("dialog")
            .card(&palette)
            .w(rems(self.width))
            .max_w(relative(0.94))
            .max_h(relative(0.9))
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_none()
                    .h(rems(2.3))
                    .pl(rems(0.8))
                    .pr(rems(0.4))
                    .flex()
                    .items_center()
                    .gap(rems(0.6))
                    .rounded_t(corner)
                    .bg(fill)
                    .text_color(ink)
                    .border_b_1()
                    .border_color(palette.hairline)
                    .child(
                        div()
                            .flex_none()
                            .font_weight(palette.strong())
                            .child(self.title),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO)
                            .text_size(rems(ui.size.small))
                            .text_color(if self.bad { ink } else { palette.muted })
                            .child(self.note),
                    )
                    .child(
                        Button::of(Command::Back, Kind::Tool)
                            .icon(Some(navgator_core::item::Icon::Glyph("\u{f00d}".into())))
                            .title("Close"),
                    ),
            )
            .children(self.body)
            .when(!self.footer.is_empty(), |card| {
                card.child(
                    div()
                        .flex_none()
                        .px(rems(0.8))
                        .py(rems(0.5))
                        .flex()
                        .items_center()
                        .gap(rems(0.5))
                        .border_t_1()
                        .border_color(palette.hairline)
                        .children(self.footer),
                )
            })
    }
}
