//! Tags. A tag has the same hue everywhere.

use crate::{
    theme::{hue_of, Shadow, Shapes},
    ui::Ui,
};
use gpui::{black, div, hsla, prelude::*, px, rems, Div};

/// `on` marks a tag that the search asks for.
pub fn tag(name: &str, on: bool, ui: &Ui) -> Div {
    let palette = &ui.palette;
    let hue = hue_of(name);
    let chip = div().flex_none().across(0.3).whitespace_nowrap().small(ui);
    if palette.shadow == Shadow::Hard {
        return chip
            .px(rems(0.35))
            .bold()
            .text_color(black())
            .bg(if on { hsla(52. / 360., 1., 0.65, 1.) } else { hsla(hue, 0.95, 0.82, 1.) })
            .border(px(1.5))
            .border_color(palette.shade)
            .rounded(palette.corner())
            .child(name.to_string());
    }
    if palette.mono {
        return chip
            .text_color(palette.hue(hue))
            .when(on, |chip| chip.bg(palette.hit))
            .child(format!("[{name}]"));
    }
    let (fill, line, text) = if palette.dark {
        (hsla(hue, 0.3, 0.2, 1.), hsla(hue, 0.3, 0.38, 1.), hsla(hue, 0.45, 0.84, 1.))
    } else {
        (hsla(hue, 0.45, 0.94, 1.), hsla(hue, 0.3, 0.78, 1.), hsla(hue, 0.55, 0.24, 1.))
    };
    chip.px(rems(0.45))
        .text_color(text)
        .bg(fill)
        .border_1()
        .border_color(if on { text } else { line })
        .rounded_full()
        .child(name.to_string())
}
