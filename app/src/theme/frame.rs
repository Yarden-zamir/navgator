//! The painted parts: the dotted page and the edge under a header.

use super::Palette;
use gpui::{
    canvas, fill, point, prelude::*, px, size, Bounds, Hsla, PathBuilder, Pixels, Styled, Window,
};

/// The dots of the page. They form one grid over the whole window, so that
/// all parts of the page fit together.
pub fn dots(palette: Palette) -> impl IntoElement + Styled {
    const STEP: f32 = 16.;
    const START: f32 = 3.;
    canvas(
        |_, _, _| {},
        move |bounds: Bounds<Pixels>, _, window, _| {
            let color = palette.ink.opacity(if palette.dark { 0.16 } else { 0.2 });
            let first = |from: Pixels| ((from - px(START)) / px(STEP)).ceil() as i32;
            for row in first(bounds.top())..first(bounds.bottom()) {
                for column in first(bounds.left())..first(bounds.right()) {
                    let at = point(px(START + STEP * column as f32), px(START + STEP * row as f32));
                    let dot = Bounds::new(at, size(px(2.), px(2.)));
                    window.paint_quad(fill(dot, color).corner_radii(px(1.)));
                }
            }
        },
    )
}

/// The lower edge of a header: teeth that grow out of the bar, or a line.
pub fn edge(palette: Palette, focused: bool) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            if focused && palette.teeth {
                paint_teeth(palette.bar, bounds, window);
            } else {
                let line = Bounds::new(bounds.origin, size(bounds.size.width, px(1.)));
                window.paint_quad(fill(line, palette.hairline));
            }
        },
    )
}

fn paint_teeth(color: Hsla, bounds: Bounds<Pixels>, window: &mut Window) {
    let tooth = bounds.size.height;
    let teeth = (bounds.size.width / (tooth * 2.4)).floor().max(1.);
    let width = bounds.size.width / teeth;
    let mut path = PathBuilder::fill();
    path.move_to(bounds.origin);
    for index in 0..teeth as usize {
        let left = bounds.left() + width * index as f32;
        path.line_to(point(left + width / 2., bounds.bottom()));
        path.line_to(point(left + width, bounds.top()));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}
