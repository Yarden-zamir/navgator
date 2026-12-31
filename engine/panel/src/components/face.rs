//! The face of an item: its picture says which one it is, a small sign in the
//! corner what kind of thing, and a ring how it goes.

// spec: docs/specs/look.md

use super::{icon::has_picture, item_icon};
use crate::{
    theme::{Palette, Shapes},
    ui::Ui,
};
use gpui::{div, prelude::*, px, rems, Div, Hsla};
use navgator_core::{
    doc::Tone,
    item::{flag, Item, State},
    plugin::Kind,
};

/// It is there, but not on this Mac.
const AWAY: &str = "\u{f0c2}";

/// The states that a glance should find.
fn ring(state: Option<&State>, palette: &Palette) -> Option<Hsla> {
    let tone = state?.tone;
    matches!(tone, Tone::Good | Tone::Wait | Tone::Bad).then(|| palette.tone(tone))
}

/// `plain` is for a selected row, and `ground` is the color behind it.
pub fn face(item: &Item, kind: &Kind, plain: Option<Hsla>, ground: Hsla, ui: &Ui) -> Div {
    let palette = ui.palette;
    let away = item.path.is_none() && item.is(flag::REMOTE);
    let sign = if away { AWAY } else { kind.sign.as_str() };
    let side = ui.size.icon * 0.72;
    // Without a picture, the sign is there already.
    let badge = (!sign.is_empty() && (away || has_picture(item, ui))).then(|| {
        div()
            .absolute()
            .right(rems(-side * 0.42))
            .bottom(rems(-side * 0.3))
            .size(rems(side))
            .middle()
            .rounded(if palette.mono { px(0.) } else { px(99.) })
            .bg(if plain.is_some() { palette.select_ink } else { palette.ink })
            .text_color(if plain.is_some() { palette.select } else { palette.surface })
            .border_1()
            .border_color(ground)
            .code()
            .text_size(rems(side * 0.72))
            .line_height(rems(side * 0.72))
            .child(sign.to_string())
    });
    let ring = ring(item.state.as_ref(), &palette).map(|color| {
        let out = rems(-0.14);
        let corner = palette.corner() * 0.6 + px(2.);
        div()
            .absolute()
            .top(out)
            .bottom(out)
            .left(out)
            .right(out)
            .border_2()
            .border_color(color)
            .rounded(corner)
    });
    div()
        .flex_none()
        .relative()
        .children(ring)
        .child(item_icon(item, kind, plain, ui))
        .children(badge)
}

/// The words of a state that asks for something.
pub fn calls(item: &Item) -> Option<&State> {
    item.state.as_ref().filter(|state| matches!(state.tone, Tone::Wait | Tone::Bad))
}
