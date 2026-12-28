//! Something is on its way.

use crate::{theme::Shapes, ui::Ui};
use gpui::{div, prelude::*, rems, Animation, AnimationExt, App, IntoElement, SharedString};
use std::time::Duration;

const FRAMES: [&str; 8] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧"];

/// Still with "Reduce motion" on.
pub fn spinner(id: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    let ui = Ui::get(cx);
    let turn = Animation::new(Duration::from_millis(800)).repeat().with_steps(FRAMES.len());
    div().flex_none().w(rems(ui.size.icon)).code().text_color(ui.palette.accent).with_animation(
        id.into(),
        turn,
        |spinner, t| {
            let frame = (t * FRAMES.len() as f32) as usize;
            spinner.child(FRAMES[frame.min(FRAMES.len() - 1)])
        },
    )
}
