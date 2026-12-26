//! The in-menu action editor: icon picker, command/address with variable chips,
//! live `when` match count, shortcut recorder, and "Try it".

use super::{config::join_args, ActionEditor, ActionMenu, EditorFocus};
use crate::{
    choice::sign,
    components::{field, glyph, input, keycap, tip, Button, Dialog, Field, Kind},
    shell::{cards::segments, Overlay, Shell},
    theme::MONO,
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, Context, CursorStyle, FontWeight, Window};
use gpui_component::input::{InputEvent, InputState};
use navgator_core::{
    command::{Chord, Command},
    config::UserAction,
    list::rule_count,
};
use std::sync::Arc;

/// Curated glyphs for the action icon picker.
const ICONS: &[(&str, &str)] = &[
    ("\u{f0e7}", "Bolt"),
    ("\u{f120}", "Terminal"),
    ("\u{f044}", "Editor"),
    ("\u{f08e}", "Open"),
    ("\u{f0ac}", "Web"),
    ("\u{f04b}", "Run"),
    ("\u{f0c3}", "Test"),
    ("\u{f0ad}", "Tool"),
    ("\u{e725}", "Git"),
    ("\u{f07b}", "Folder"),
    ("\u{f135}", "Launch"),
    ("\u{f005}", "Star"),
];

/// Placeholder variables offered as clickable chips in the action editor.
const BASE_VARS: &[&str] = &["{path}", "{name}", "{url}", "{site}", "{id}"];

impl Shell {
    /// Open the inline action editor inside the action menu.
    pub(crate) fn open_action_editor(
        &mut self,
        existing: Option<&UserAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing_id = existing.map(|action| action.id.clone());
        let init_label = existing
            .map(|action| action.label.clone())
            .unwrap_or_default();
        let init_icon = existing
            .and_then(|action| action.icon.clone())
            .unwrap_or_else(|| ICONS[0].0.to_string());
        let is_url = existing.is_some_and(|action| action.open.is_some());
        let init_cmd = existing
            .map(|action| {
                action
                    .open
                    .clone()
                    .unwrap_or_else(|| join_args(&action.run))
            })
            .unwrap_or_else(|| "open -a Terminal {path}".to_string());
        let terminal = existing.is_some_and(|action| action.terminal);
        let init_when = existing
            .map(|action| action.when.clone())
            .unwrap_or_default();
        let key = editing_id.as_ref().and_then(|id| {
            self.config
                .keys
                .iter()
                .find(|(_, target)| *target == id)
                .map(|(chord, _)| chord.clone())
        });

        let label = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Such as Open in Ghostty");
            state.set_value(init_label, window, cx);
            state
        });
        let command = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(if is_url {
                "https://example.com/{name}"
            } else {
                "code {path}"
            });
            state.set_value(init_cmd, window, cx);
            state
        });
        let when = cx.new(|cx| {
            let mut state =
                InputState::new(window, cx).placeholder("Empty = all items (e.g. lang:rust)");
            state.set_value(init_when, window, cx);
            state
        });
        let subs = vec![
            cx.subscribe_in(&label, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Focus) {
                    this.set_editor_focus(EditorFocus::Label, cx);
                } else if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&command, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Focus) {
                    this.set_editor_focus(EditorFocus::Command, cx);
                } else if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&when, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Focus) {
                    this.set_editor_focus(EditorFocus::When, cx);
                } else if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            menu.editor = Some(ActionEditor {
                editing_id,
                label,
                icon: init_icon,
                is_url,
                command,
                terminal,
                when,
                key,
                recording_key: false,
                focus: EditorFocus::Label,
                problem: None,
                _subs: subs,
            });
        }
        self.apply_focus(window, cx);
        cx.notify();
    }

    fn set_editor_focus(&mut self, focus: EditorFocus, cx: &mut Context<Self>) {
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            if let Some(editor) = &mut menu.editor {
                editor.focus = focus;
                editor.recording_key = false;
                cx.notify();
            }
        }
    }

    /// Edit the user action with `id` inside the action menu.
    pub(crate) fn edit_user_action(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = self
            .config
            .actions
            .iter()
            .find(|action| action.id == id)
            .cloned();
        if let Some(existing) = existing {
            self.open_action_editor(Some(&existing), window, cx);
        }
    }

    /// Run the unsaved action from the editor once against the selected item.
    pub fn try_editor_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (draft, item) = match &self.overlay {
            Some(Overlay::Actions(menu)) => match &menu.editor {
                Some(editor) => (
                    editor.draft("preview".to_string(), cx),
                    Arc::clone(&menu.item),
                ),
                None => return,
            },
            _ => return,
        };
        match draft.effect(&item) {
            Some(effect) => {
                if let Some(Overlay::Actions(menu)) = &mut self.overlay {
                    if let Some(editor) = &mut menu.editor {
                        editor.problem = None;
                    }
                }
                self.perform(effect, window, cx);
                let name = if draft.label.is_empty() {
                    "action".to_string()
                } else {
                    draft.label
                };
                self.say(format!("Tried {name}"), window, cx);
            }
            None => {
                self.set_editor_problem(
                    "Enter a command or address (or a placeholder that this item has)",
                    cx,
                );
            }
        }
    }

    pub(super) fn set_editor_problem(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            if let Some(editor) = &mut menu.editor {
                editor.problem = Some(text.to_string());
            }
        }
        cx.notify();
    }

    fn insert_editor_var(&mut self, var: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Actions(menu)) = &mut self.overlay else {
            return;
        };
        let Some(editor) = &mut menu.editor else {
            return;
        };
        let cmd = editor.command.clone();
        let current = cmd.read(cx).value().to_string();
        let next = if editor.is_url || current.is_empty() || current.ends_with([' ', '/', '=', '{'])
        {
            format!("{current}{var}")
        } else {
            format!("{current} {var}")
        };
        editor.focus = EditorFocus::Command;
        cmd.update(cx, |input, cx| {
            input.set_value(next, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn action_editor_card(
        &self,
        menu: &ActionMenu,
        editor: &ActionEditor,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let title = if editor.editing_id.is_some() {
            "Edit action"
        } else {
            "New action"
        };
        let catalog = self.host.catalog();
        let total = catalog.entries.len();
        let when_text = editor.when.read(cx).value().to_string();
        let matches = rule_count(&catalog, when_text.trim(), self.host.world().now());
        let match_hint = if when_text.trim().is_empty() {
            format!("Applies to all {total} items")
        } else {
            format!("Matches {matches} of {total} items")
        };

        let icons =
            div()
                .flex()
                .flex_wrap()
                .gap(rems(0.25))
                .children(ICONS.iter().enumerate().map(|(index, (glyph_str, name))| {
                    let on = editor.icon == *glyph_str;
                    let picked = (*glyph_str).to_string();
                    div()
                        .id(("icon-pick", index))
                        .size(rems(1.7))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(palette.corner())
                        .border_1()
                        .cursor(CursorStyle::PointingHand)
                        .tooltip(tip(*name, None))
                        .map(|cell| {
                            if on {
                                cell.bg(palette.select)
                                    .border_color(palette.accent)
                                    .text_color(palette.select_ink)
                            } else {
                                cell.bg(palette.surface)
                                    .border_color(palette.hairline)
                                    .text_color(palette.muted)
                                    .hover(move |style| {
                                        style.bg(palette.raised).text_color(palette.ink)
                                    })
                            }
                        })
                        .child(glyph(*glyph_str, ui))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                                if let Some(editor) = &mut menu.editor {
                                    editor.icon = picked.clone();
                                }
                            }
                            cx.notify();
                        }))
                }));

        let mut vars: Vec<String> = BASE_VARS.iter().map(|s| (*s).to_string()).collect();
        for key in menu.item.facts.keys().take(4) {
            let token = format!("{{{key}}}");
            if !vars.contains(&token) {
                vars.push(token);
            }
        }
        let var_chips =
            div()
                .flex()
                .flex_wrap()
                .gap(rems(0.25))
                .children(vars.into_iter().enumerate().map(|(index, var)| {
                    let insert = var.clone();
                    div()
                        .id(("var-chip", index))
                        .px(rems(0.35))
                        .py(rems(0.1))
                        .rounded(palette.corner())
                        .bg(palette.raised)
                        .border_1()
                        .border_color(palette.hairline)
                        .font_family(MONO)
                        .text_size(rems(ui.size.small))
                        .text_color(palette.muted)
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |style| {
                            style.border_color(palette.accent).text_color(palette.ink)
                        })
                        .child(var)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.insert_editor_var(&insert, window, cx);
                        }))
                }));

        let this = cx.weak_entity();
        let kind_toggle = segments(
            200,
            &[
                ("run".to_string(), "Program".to_string()),
                ("open".to_string(), "Address".to_string()),
            ],
            if editor.is_url { "open" } else { "run" },
            ui,
            move |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                        if let Some(editor) = &mut menu.editor {
                            editor.is_url = !editor.is_url;
                            let placeholder = if editor.is_url {
                                "https://example.com/{name}"
                            } else {
                                "code {path}"
                            };
                            editor.command.update(cx, |input, cx| {
                                input.set_placeholder(placeholder, window, cx);
                            });
                        }
                    }
                    cx.notify();
                });
            },
        );

        let this_term = cx.weak_entity();
        let terminal_toggle = segments(
            201,
            &[
                ("false".to_string(), "Background".to_string()),
                ("true".to_string(), "Terminal".to_string()),
            ],
            if editor.terminal { "true" } else { "false" },
            ui,
            move |_, _, cx| {
                let _ = this_term.update(cx, |this, cx| {
                    if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                        if let Some(editor) = &mut menu.editor {
                            editor.terminal = !editor.terminal;
                        }
                    }
                    cx.notify();
                });
            },
        );

        let recorded_chord = editor.key.as_deref().and_then(|s| s.parse::<Chord>().ok());
        let key_row = div()
            .flex()
            .items_center()
            .gap(rems(0.5))
            .child(
                div()
                    .id("record-key")
                    .h(rems(1.7))
                    .px(rems(0.6))
                    .flex()
                    .items_center()
                    .gap(rems(0.4))
                    .rounded(palette.corner())
                    .border_1()
                    .border_color(if editor.recording_key {
                        palette.accent
                    } else {
                        palette.line
                    })
                    .bg(if editor.recording_key {
                        palette.select
                    } else {
                        palette.surface
                    })
                    .text_size(rems(ui.size.small + 0.04))
                    .cursor(CursorStyle::PointingHand)
                    .child(if editor.recording_key {
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Press a key…")
                            .into_any_element()
                    } else if let Some(chord) = &recorded_chord {
                        keycap(chord, false, ui).into_any_element()
                    } else {
                        div()
                            .text_color(palette.muted)
                            .child("Record shortcut")
                            .into_any_element()
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                            if let Some(editor) = &mut menu.editor {
                                editor.recording_key = !editor.recording_key;
                            }
                        }
                        this.apply_focus(window, cx);
                        cx.notify();
                    })),
            )
            .when(editor.key.is_some(), |row| {
                row.child(
                    Button::new("clear-key", "Clear", Kind::Plain).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                                if let Some(editor) = &mut menu.editor {
                                    editor.key = None;
                                    editor.recording_key = false;
                                }
                            }
                            cx.notify();
                        },
                    )),
                )
            });

        let is_editing = editor.editing_id.is_some();
        Dialog::new(title, 42.)
            .note(menu.title.clone())
            .child(
                div()
                    .id("action-editor")
                    .flex_shrink(1.)
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(rems(0.9))
                    .flex()
                    .flex_col()
                    .gap(rems(0.7))
                    .child(field(
                        Field {
                            label: "Name".into(),
                            required: true,
                            active: editor.focus == EditorFocus::Label,
                            ..Field::default()
                        },
                        input(&editor.label).into_any_element(),
                        true,
                        ui,
                    ))
                    .child(field(
                        Field {
                            label: "Icon".into(),
                            ..Field::default()
                        },
                        icons.into_any_element(),
                        false,
                        ui,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(rems(0.6))
                            .child(kind_toggle)
                            .when(!editor.is_url, |row| row.child(terminal_toggle)),
                    )
                    .child(
                        field(
                            Field {
                                label: if editor.is_url { "Address" } else { "Command" }.into(),
                                required: true,
                                active: editor.focus == EditorFocus::Command,
                                ..Field::default()
                            },
                            input(&editor.command).into_any_element(),
                            true,
                            ui,
                        )
                        .child(var_chips),
                    )
                    .child(field(
                        Field {
                            label: "Where it applies".into(),
                            hint: match_hint.into(),
                            active: editor.focus == EditorFocus::When,
                            ..Field::default()
                        },
                        input(&editor.when).into_any_element(),
                        true,
                        ui,
                    ))
                    .child(field(
                        Field {
                            label: "Shortcut".into(),
                            ..Field::default()
                        },
                        key_row.into_any_element(),
                        false,
                        ui,
                    ))
                    .children(editor.problem.as_ref().map(|problem| {
                        div()
                            .px(rems(0.5))
                            .py(rems(0.3))
                            .rounded(palette.corner())
                            .bg(palette.error)
                            .text_color(palette.error_ink)
                            .text_size(rems(ui.size.small))
                            .child(problem.clone())
                    })),
            )
            .footer(
                Button::new("try-action", "Try it", Kind::Plain)
                    .icon(sign("\u{f04b}"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.try_editor_action(window, cx)),
                    ),
            )
            .footer(div().when(is_editing, |slot| {
                slot.child(
                    Button::new("delete-action", "Delete", Kind::Danger).on_click(
                        cx.listener(|this, _, window, cx| this.delete_editor_action(window, cx)),
                    ),
                )
            }))
            .footer(div().flex_1())
            .footer(
                Button::of(Command::Back, Kind::Plain)
                    .label("Back")
                    .icon(None),
            )
            .footer(
                Button::of(Command::Confirm, Kind::Primary)
                    .label("Save")
                    .icon(None)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.save_editor_action(window, cx)),
                    ),
            )
            .into_any_element()
    }
}
