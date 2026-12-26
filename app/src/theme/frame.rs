//! The painted parts: the dotted page, the edge under a header, and the eyes.

use super::{Palette, Shadow};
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
                    let at = point(
                        px(START + STEP * column as f32),
                        px(START + STEP * row as f32),
                    );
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

/// Two small eyes that show state: the pupils follow the selection through
/// the list (`look` from 0 to 1) and the lids close while navgator works.
pub fn eyes(palette: Palette, look: f32, busy: bool) -> impl IntoElement + Styled {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let radius = bounds.size.height / 2.;
            let round = if palette.mono { px(0.) } else { radius };
            let sticker = palette.shadow == Shadow::Hard;
            for index in 0..2 {
                let center = point(
                    bounds.left() + radius + radius * 2.4 * index as f32,
                    bounds.top() + radius,
                );
                if busy {
                    let lid = Bounds::centered_at(center, size(radius * 1.6, px(2.)));
                    window.paint_quad(fill(lid, palette.accent).corner_radii(px(1.)));
                    continue;
                }
                let ball = Bounds::centered_at(center, size(radius * 2., radius * 2.));
                if sticker {
                    // Yellow eyes with a thick ink ring.
                    window.paint_quad(fill(ball, palette.line).corner_radii(radius));
                    let inner = radius - px(2.);
                    let white = Bounds::centered_at(center, size(inner * 2., inner * 2.));
                    window.paint_quad(fill(white, palette.wait).corner_radii(inner));
                } else {
                    window.paint_quad(fill(ball, palette.accent).corner_radii(round));
                }
                let travel = radius * 0.7;
                let pupil = point(
                    center.x,
                    center.y - travel / 2. + travel * look.clamp(0., 1.),
                );
                let ink = if sticker {
                    gpui::black()
                } else {
                    palette.accent_ink
                };
                let shape = Bounds::centered_at(pupil, size(radius * 0.42, radius * 0.95));
                window.paint_quad(fill(shape, ink).corner_radii(round * 0.21));
            }
        },
    )
}
