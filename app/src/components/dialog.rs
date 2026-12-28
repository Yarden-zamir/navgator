//! A card above the app.

use super::{Button, Kind};
use crate::{theme::Shapes, ui::Ui};
use gpui::{div, prelude::*, relative, rems, AnyElement, App, IntoElement, SharedString, Window};
use navgator_core::{command::Command, item::Icon};

/// Dims what is below and keeps the pointer away from it, also from a web
/// page in the preview. A click next to the card goes back.
pub fn scrim(card: impl IntoElement, ui: &Ui) -> impl IntoElement {
    div()
        .id("scrim")
        .cover()
        .occlude()
        .bg(gpui::black().opacity(if ui.palette.dark { 0.45 } else { 0.2 }))
        .flex()
        .justify_center()
        .items_start()
        .pt(relative(0.11))
        .on_click(|_, window, cx| Ui::run(&Command::Back.into(), window, cx))
        .child(card)
}

#[derive(IntoElement, Default)]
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
        Self { title: title.into(), width, ..Self::default() }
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
        let (fill, ink, quiet) = match self.bad {
            true => (palette.error, palette.error_ink, palette.error_ink),
            false => (palette.bar, palette.bar_ink, palette.muted),
        };
        let header = div()
            .flex_none()
            .h(rems(2.3))
            .pl(rems(0.8))
            .pr(rems(0.4))
            .across(0.6)
            .rounded_t(palette.card_corner() - palette.edge())
            .bg(fill)
            .text_color(ink)
            .border_b_1()
            .border_color(palette.hairline)
            .child(div().flex_none().font_weight(palette.strong()).child(self.title))
            .child(div().rest().truncate().code().small(ui).text_color(quiet).child(self.note))
            .child(
                Button::of(Command::Back, Kind::Tool).icon(Icon::glyph("\u{f00d}")).title("Close"),
            );
        div()
            .id("dialog")
            .card(&palette)
            .w(rems(self.width))
            .max_w(relative(0.94))
            .max_h(relative(0.9))
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(header)
            .children(self.body)
            .when(!self.footer.is_empty(), |card| {
                card.child(
                    div()
                        .flex_none()
                        .pad(0.8, 0.5)
                        .across(0.5)
                        .border_t_1()
                        .border_color(palette.hairline)
                        .children(self.footer),
                )
            })
    }
}
