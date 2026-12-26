//! The shapes that controls and cards share.

use super::Palette;
use gpui::{prelude::FluentBuilder, Styled};

pub trait Shapes: Styled + FluentBuilder + Sized {
    /// The border and corner of a control.
    fn outlined(self, palette: &Palette) -> Self {
        self.border(palette.edge())
            .border_color(palette.line)
            .rounded(palette.corner())
    }

    /// A surface above the page.
    fn card(self, palette: &Palette) -> Self {
        self.border(palette.edge())
            .border_color(palette.line)
            .rounded(palette.card_corner())
            .bg(palette.surface)
            .shadow(palette.card_shadow())
    }
}

impl<T: Styled + FluentBuilder> Shapes for T {}
