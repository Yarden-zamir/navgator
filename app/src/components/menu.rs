//! The rows of a menu.

use super::{icon, keycap, row};
use crate::ui::Ui;
use gpui::{
    div, prelude::*, rems, AnyElement, App, IntoElement, ScrollHandle, SharedString, Window,
};
use navgator_core::{command::Chord, item::Icon};
use std::rc::Rc;

/// The group of each row, for what shows only below the pointer.
pub const ROW: &str = "menu-row";

#[derive(Clone, Debug, Default)]
pub struct MenuRow {
    pub icon: Option<Icon>,
    pub label: SharedString,
    /// Quiet text after the label.
    pub about: SharedString,
    pub key: Option<Chord>,
    /// The choice that holds now.
    pub on: bool,
    /// A line above the row starts another part of the menu.
    pub line: bool,
    /// It works but does not count now.
    pub faint: bool,
    /// Not one of the things to choose from, but what can be done with them.
    pub quiet: bool,
}

/// `tools` stand at the end of a row. They can hide until the pointer is on it,
/// whose group is [`ROW`].
pub fn menu(
    rows: &[MenuRow],
    selected: usize,
    empty: impl IntoElement,
    scroll: &ScrollHandle,
    ui: &Ui,
    tools: impl Fn(usize) -> Option<AnyElement>,
    pick: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let pick = Rc::new(pick);
    let palette = ui.palette;
    div()
        .id("menu")
        .flex_1()
        .min_h_0()
        .max_h(rems(ui.size.row * 14.5))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .py(rems(0.3))
        .when(rows.is_empty(), |list| {
            list.child(div().px(rems(0.8)).py(rems(0.4)).text_color(palette.muted).child(empty))
        })
        .children(rows.iter().enumerate().map(|(index, entry)| {
            let pick = Rc::clone(&pick);
            let quiet =
                if index == selected { palette.select_ink.opacity(0.85) } else { palette.muted };
            row(("menu-row", index), index == selected, true, ui)
                .group(ROW)
                .px(rems(0.8))
                .when(entry.faint, |row| row.opacity(0.6))
                .when(entry.quiet && index != selected, |row| row.text_color(palette.muted))
                .when(entry.line && index > 0, |row| {
                    row.border_t_1().border_color(palette.hairline)
                })
                .child(match &entry.icon {
                    Some(own) => icon(own, &entry.label, ui).text_color(quiet),
                    None => super::glyph("", ui),
                })
                .when(!entry.label.is_empty(), |row| {
                    row.child(div().flex_none().child(entry.label.clone()))
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(rems(ui.size.small))
                        .text_color(quiet)
                        .child(entry.about.clone()),
                )
                .when(entry.on, |row| row.child(super::glyph("\u{f00c}", ui).text_color(quiet)))
                .children(entry.key.as_ref().map(|key| keycap(key, ui.lit(key), ui)))
                .children(tools(index))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    pick(index, window, cx);
                })
        }))
        .into_any_element()
}
