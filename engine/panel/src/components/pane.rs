//! A pane: a header, a body and a frame that says who has the keyboard.
//!
//! Three signs, so that it reads from the corner of the eye and without
//! colors: an accent frame, a header in another tone, and full strength of the
//! selection inside. The last one is up to the body.

use crate::{
    theme::{self, FocusStyle, Shapes},
    ui::Ui,
};
use gpui::{
    div, prelude::*, px, rems, Animation, AnimationExt, AnyElement, App, IntoElement, SharedString,
    Window,
};
use std::time::Duration;

/// The room around a pane that is a card. Its shadow falls into it.
const GUTTER: f32 = 0.3;
const TOOTH: f32 = 0.3;

#[derive(IntoElement)]
pub struct Pane {
    id: SharedString,
    focused: bool,
    header: AnyElement,
    body: AnyElement,
}

impl Pane {
    pub fn new(
        id: impl Into<SharedString>,
        focused: bool,
        header: impl IntoElement,
        body: impl IntoElement,
    ) -> Self {
        let (header, body) = (header.into_any_element(), body.into_any_element());
        Self { id: id.into(), focused, header, body }
    }
}

impl RenderOnce for Pane {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = Ui::get(cx);
        let palette = ui.palette;
        let focused = self.focused;
        let tint = palette.accent.opacity(if palette.dark { 0.14 } else { 0.1 });
        let (fill, ink) = match (focused, palette.focus) {
            (true, _) if palette.teeth => (palette.bar, palette.bar_ink),
            (true, FocusStyle::Invert) => (palette.raised, palette.ink),
            (true, _) => (palette.surface.blend(tint), palette.ink),
            (false, _) => (palette.surface, palette.muted),
        };
        let header = div().flex_none().h(rems(ui.size.header)).bg(fill).text_color(ink);
        let edge = theme::edge(palette, focused);
        let content = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.surface)
            .overflow_hidden()
            .child(header.child(self.header))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(self.body)
                    .child(edge.absolute().top_0().left_0().right_0().h(rems(TOOTH))),
            )
            .when(focused, |content| {
                let frame = px(if palette.cards { 3. } else { 2. });
                let frame = div().cover().border(frame).border_color(palette.accent);
                let quick = Animation::new(Duration::from_millis(110));
                content.child(frame.with_animation(self.id, quick, |frame, t| frame.opacity(t)))
            });
        if !palette.cards {
            return content.into_any_element();
        }
        let shade = if focused { palette.shade } else { palette.shade.opacity(0.35) };
        let card = content
            .outlined(&palette)
            .rounded(palette.card_corner())
            .shadow(palette.hard_shadow(palette.shadow_offset, shade))
            .when(!focused, |card| card.border_color(palette.line.opacity(0.55)));
        div()
            .size_full()
            .p(rems(GUTTER))
            // The shadow falls to the right and down.
            .pr(rems(GUTTER * 1.6))
            .pb(rems(GUTTER * 1.6))
            .child(card)
            .into_any_element()
    }
}
