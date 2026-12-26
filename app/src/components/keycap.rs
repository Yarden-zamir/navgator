//! Keys as they look on the keyboard, and tooltips that name them.

use crate::{
    theme::MONO,
    ui::{Does, Ui},
};
use gpui::{prelude::*, rems, AnyView, App, Div, SharedString, Window};
use gpui_component::tooltip::Tooltip;
use navgator_core::command::Chord;

/// One key. `lit` is for the key that the held modifiers wait for.
pub fn keycap(chord: &Chord, lit: bool, ui: &Ui) -> Div {
    let palette = &ui.palette;
    // Neither of our fonts has the usual sign for Enter.
    let signs = chord.signs().replace('↵', "\u{f0311}");
    gpui::div()
        .flex_none()
        .font_family(MONO)
        .font_weight(gpui::FontWeight::NORMAL)
        .text_size(rems(0.68))
        .line_height(rems(1.))
        .px(rems(0.3))
        .border_1()
        .rounded(palette.corner() * 0.6)
        .whitespace_nowrap()
        .map(|cap| {
            if lit {
                cap.bg(palette.accent)
                    .border_color(palette.accent)
                    .text_color(palette.accent_ink)
            } else {
                cap.bg(palette.surface)
                    .border_color(palette.line)
                    .text_color(palette.muted)
            }
        })
        .child(signs)
}

/// A tooltip with the name of a control and its key.
pub fn tip(
    text: impl Into<SharedString>,
    does: Option<Does>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| {
        let (text, does) = (text.clone(), does.clone());
        Tooltip::element(move |_, cx| {
            let ui = Ui::get(cx);
            let key = does.as_ref().and_then(|does| ui.key(does));
            gpui::div()
                .flex()
                .items_center()
                .gap(rems(0.5))
                .max_w(rems(32.))
                .text_size(rems(0.8))
                .child(text.clone())
                .children(key.map(|key| keycap(&key, false, ui)))
        })
        .build(window, cx)
    }
}
