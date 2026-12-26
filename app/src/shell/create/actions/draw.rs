//! Drawing the action menu and its rows.

use super::{ActionEntry, ActionMenu};
use crate::{
    components::{glyph, icon, keycap, row, tip, Dialog},
    shell::Shell,
    theme::MONO,
    ui::{Does, Ui},
};
use gpui::{div, prelude::*, rems, AnyElement, Context, CursorStyle};
use navgator_core::{command::Command, user};

impl Shell {
    pub(crate) fn action_menu_card(
        &self,
        menu: &ActionMenu,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(editor) = &menu.editor {
            let title = if editor.read(cx).edit.is_new() {
                "New action"
            } else {
                "Edit action"
            };
            let page = div()
                .id("action-editor")
                .flex_shrink(1.)
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&menu.scroll)
                .p(rems(0.9))
                .child(editor.clone());
            return Dialog::new(title, 42.)
                .note(menu.title.clone())
                .child(page)
                .footer(editor.read(cx).buttons(editor))
                .into_any_element();
        }
        let palette = ui.palette;
        let show_search = menu.entries.len() > 6 || !menu.text.is_empty();
        let rows = menu
            .shown
            .iter()
            .enumerate()
            .map(|(visible_idx, &entry_idx)| {
                self.action_menu_row(
                    visible_idx,
                    &menu.entries[entry_idx],
                    visible_idx == menu.at,
                    ui,
                    cx,
                )
            })
            .collect::<Vec<_>>();
        let note = ui
            .keymap
            .chord(Command::EditEntry)
            .map(|chord| format!("{} edit", chord.signs()))
            .unwrap_or_default();

        Dialog::new(menu.title.clone(), 36.)
            .note(note)
            .child(div().when(show_search, |line| {
                line.flex_none()
                    .px(rems(0.8))
                    .h(rems(2.))
                    .flex()
                    .items_center()
                    .gap(rems(0.4))
                    .border_b_1()
                    .border_color(palette.hairline)
                    .child(glyph("\u{f002}", ui).text_color(palette.muted))
                    .child(if menu.text.is_empty() {
                        div().text_color(palette.muted).child("Type to find")
                    } else {
                        div().child(format!("{}▏", menu.text))
                    })
            }))
            .child(
                div()
                    .id("action-menu")
                    .flex_1()
                    .min_h_0()
                    .max_h(rems(ui.size.row * 14.5))
                    .overflow_y_scroll()
                    .track_scroll(&self.overlay_scroll)
                    .py(rems(0.3))
                    .children(rows),
            )
            .into_any_element()
    }

    fn action_menu_row(
        &self,
        index: usize,
        entry: &ActionEntry,
        selected: bool,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let quiet = if selected {
            palette.select_ink.opacity(0.85)
        } else {
            palette.muted
        };
        match entry {
            ActionEntry::Action { action, hidden } => {
                let is_user = action.plugin == user::ID;
                let does = Does::action(action.clone(), None);
                let key = ui.key(&does);
                let action_id = action.id.clone();
                let action_move = action.clone();
                let action_hide = action.clone();
                let hidden_flag = *hidden;
                let row_controls = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.1))
                    .when(!selected && !*hidden, |controls| {
                        controls
                            .invisible()
                            .group_hover("action-row", |style| style.visible())
                    })
                    .when(is_user, |r| {
                        r.child(
                            div()
                                .id(("edit-action", index))
                                .px(rems(0.25))
                                .rounded(palette.corner())
                                .font_family(MONO)
                                .text_size(rems(ui.size.small))
                                .text_color(quiet)
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |style| {
                                    style.bg(palette.accent).text_color(palette.accent_ink)
                                })
                                .tooltip(tip("Edit action", Some(Command::EditEntry.into())))
                                .child("\u{f044}")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_action_editor(Some(&action_id), window, cx);
                                })),
                        )
                    })
                    .when(!is_user && !*hidden, |r| {
                        r.child(
                            div()
                                .id(("up-action", index))
                                .px(rems(0.25))
                                .rounded(palette.corner())
                                .font_family(MONO)
                                .text_size(rems(ui.size.small))
                                .text_color(quiet)
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |style| {
                                    style.bg(palette.accent).text_color(palette.accent_ink)
                                })
                                .tooltip(tip("Move up", None))
                                .child("\u{f062}")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.move_plugin_action_up(&action_move, window, cx);
                                })),
                        )
                    })
                    .when(!is_user, |r| {
                        r.child(
                            div()
                                .id(("hide-action", index))
                                .px(rems(0.25))
                                .rounded(palette.corner())
                                .font_family(MONO)
                                .text_size(rems(ui.size.small))
                                .text_color(quiet)
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |style| {
                                    style.bg(palette.accent).text_color(palette.accent_ink)
                                })
                                .tooltip(tip(
                                    if hidden_flag {
                                        "Show again"
                                    } else {
                                        "Hide action"
                                    },
                                    None,
                                ))
                                .child(if hidden_flag { "\u{f06e}" } else { "\u{f070}" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.toggle_hide_plugin_action(
                                        &action_hide,
                                        !hidden_flag,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    });
                row(("action-row", index), selected, true, ui)
                    .group("action-row")
                    .px(rems(0.8))
                    .when(*hidden, |r| r.opacity(0.6))
                    .child(match &action.icon {
                        Some(own) => icon(own, &action.label, ui).text_color(quiet),
                        None => glyph("\u{f0e7}", ui).text_color(quiet),
                    })
                    .child(div().flex_none().child(action.label.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(ui.size.small))
                            .text_color(quiet)
                            .child(if *hidden {
                                "hidden".to_string()
                            } else if is_user {
                                "yours".to_string()
                            } else {
                                String::new()
                            }),
                    )
                    .children(key.as_ref().map(|chord| keycap(chord, ui.lit(chord), ui)))
                    .child(row_controls)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.pick_action_at(index, window, cx);
                    }))
                    .into_any_element()
            }
            ActionEntry::ToggleHidden(count) => row(("action-hidden", index), selected, true, ui)
                .px(rems(0.8))
                .text_color(quiet)
                .child(glyph("\u{f070}", ui).text_color(quiet))
                .child(
                    div()
                        .text_size(rems(ui.size.small))
                        .child(format!("Hidden actions ({count})")),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.pick_action_at(index, window, cx);
                }))
                .into_any_element(),
            ActionEntry::Add => row(("action-add", index), selected, true, ui)
                .px(rems(0.8))
                .when(index > 0, |r| r.border_t_1().border_color(palette.hairline))
                .when(!selected, |r| r.text_color(palette.muted))
                .child(glyph("\u{f067}", ui).text_color(quiet))
                .child("Add an action")
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.pick_action_at(index, window, cx);
                }))
                .into_any_element(),
        }
    }
}
