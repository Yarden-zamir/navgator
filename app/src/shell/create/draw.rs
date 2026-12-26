//! Draw the unified create sheet.

use super::{CreateFocus, CreateSheet};
use crate::{
    components::{field, icon, input, problem_card, row, spinner, Button, Dialog, Field, Kind},
    shell::{cards::segments, Shell},
    theme::{Shapes, MONO},
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, Context, CursorStyle, FontWeight};
use navgator_core::{command::Command, plugin::FieldKind};

impl Shell {
    pub(crate) fn create_card(
        &self,
        sheet: &CreateSheet,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let note = sheet
            .near
            .as_ref()
            .map(|item| item.name.clone())
            .unwrap_or_default();
        let active_creator = sheet.active_creator();
        let verb = active_creator
            .map(|creator| confirm_verb(&creator.label))
            .unwrap_or_else(|| "Create".to_string());
        let smart_active = sheet.focus == CreateFocus::Smart;
        let smart_wrong = sheet.primary_wrong(cx);
        let running = sheet.running.and_then(|id| self.running(id));
        let result = sheet.outlook.result.clone();

        // Top smart input frame.
        let smart_box = div()
            .flex()
            .flex_col()
            .gap(rems(0.25))
            .child(
                div()
                    .px(rems(0.6))
                    .min_h(rems(2.2))
                    .flex()
                    .items_center()
                    .gap(rems(0.5))
                    .bg(palette.surface)
                    .outlined(&palette)
                    .when(smart_active, |frame| frame.border_color(palette.accent))
                    .when(smart_wrong.is_some(), |frame| {
                        frame.border_color(palette.error_ink)
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(rems(ui.size.text + 0.08))
                            .child(input(&sheet.smart)),
                    )
                    .children(sheet.detected.badge.map(|badge| {
                        div()
                            .flex_none()
                            .px(rems(0.4))
                            .py(rems(0.1))
                            .rounded(palette.corner())
                            .bg(palette.raised)
                            .border_1()
                            .border_color(palette.hairline)
                            .text_size(rems(ui.size.small))
                            .text_color(palette.muted)
                            .child(badge)
                    })),
            )
            .children(smart_wrong.map(|wrong| {
                div()
                    .text_size(rems(ui.size.small))
                    .text_color(palette.error_ink)
                    .child(wrong)
            }))
            .when(smart_active && !sheet.suggestions.is_empty(), |box_| {
                box_.child(self.create_suggestions(sheet, ui, cx))
            });

        // Row of creator kinds.
        let kinds = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems(0.35))
            .children(sheet.creators.iter().enumerate().map(|(index, creator)| {
                let on = index == sheet.active;
                div()
                    .id(("create-kind", index))
                    .h(rems(1.75))
                    .px(rems(0.55))
                    .flex()
                    .items_center()
                    .gap(rems(0.35))
                    .rounded(palette.corner())
                    .border(palette.edge())
                    .text_size(rems(ui.size.small + 0.04))
                    .cursor(CursorStyle::PointingHand)
                    .map(|pill| {
                        if on {
                            pill.bg(palette.select)
                                .border_color(palette.accent)
                                .text_color(palette.select_ink)
                                .font_weight(FontWeight::BOLD)
                        } else {
                            pill.bg(palette.surface)
                                .border_color(palette.line)
                                .text_color(palette.muted)
                                .hover(move |style| {
                                    style.bg(palette.raised).text_color(palette.ink)
                                })
                        }
                    })
                    .children(
                        creator
                            .icon
                            .as_ref()
                            .map(|own| icon(own, &creator.label, ui)),
                    )
                    .child(creator.label.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.select_create_kind(index, true, window, cx);
                    }))
            }));

        // Secondary fields of the active creator.
        let visible_secondary: Vec<usize> = (0..sheet.secondary.len())
            .filter(|&at| sheet.shows_secondary(at, cx))
            .collect();
        let fields = visible_secondary
            .into_iter()
            .map(|at| self.create_secondary_field(sheet, at, ui, cx))
            .collect::<Vec<_>>();

        Dialog::new("New", 42.)
            .note(note)
            .child(
                div()
                    .id("create-body")
                    .flex_shrink(1.)
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(rems(0.9))
                    .flex()
                    .flex_col()
                    .gap(rems(0.75))
                    .child(smart_box)
                    .child(kinds)
                    .children(fields)
                    .when(!result.is_empty(), |page| {
                        page.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(rems(0.4))
                                .px(rems(0.5))
                                .py(rems(0.3))
                                .rounded(palette.corner())
                                .bg(palette.raised)
                                .font_family(MONO)
                                .text_size(rems(ui.size.small))
                                .text_color(palette.muted)
                                .child("→")
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .child(self.host.world().show_path(&result)),
                                ),
                        )
                    })
                    .children(
                        sheet
                            .problem
                            .as_ref()
                            .map(|problem| problem_card(problem, None, ui)),
                    )
                    .children(running.map(|run| {
                        let last = run.messages.last().cloned().unwrap_or_default();
                        div()
                            .flex()
                            .items_center()
                            .gap(rems(0.5))
                            .child(spinner("create-runs", cx))
                            .child(last)
                    })),
            )
            .footer(div().flex_1().flex().items_center().gap(rems(0.75)).when(
                sheet.creators.len() > 1,
                |hints| {
                    hints
                        .child(
                            Button::of(Command::Accept, Kind::Hint)
                                .label("Switch kind")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let next = match &this.overlay {
                                        Some(crate::shell::Overlay::Create(sheet))
                                            if !sheet.creators.is_empty() =>
                                        {
                                            Some((sheet.active + 1) % sheet.creators.len())
                                        }
                                        _ => None,
                                    };
                                    if let Some(next) = next {
                                        this.select_create_kind(next, true, window, cx);
                                    }
                                })),
                        )
                        .child(
                            Button::of(Command::Down, Kind::Hint)
                                .label("Options")
                                .on_click(cx.listener(|_, _, _, _| {})),
                        )
                },
            ))
            .footer(
                Button::of(Command::Back, Kind::Plain)
                    .label("Cancel")
                    .icon(None),
            )
            .footer(
                Button::of(Command::Confirm, Kind::Primary)
                    .label(verb)
                    .icon(None)
                    .on_click(cx.listener(|this, _, window, cx| this.create_submit(window, cx))),
            )
            .into_any_element()
    }

    fn create_secondary_field(
        &self,
        sheet: &CreateSheet,
        at: usize,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (_, own) = &sheet.secondary[at];
        let active = sheet.focus == CreateFocus::Field(at);
        let now = own.text(cx);
        let control = match (&own.field.kind, own.control()) {
            (_, Some(input)) => input.into_any_element(),
            (FieldKind::Choice(all), _) => {
                let values = all
                    .iter()
                    .map(|one| {
                        let label = if one.label.is_empty() {
                            one.value.clone()
                        } else {
                            one.label.clone()
                        };
                        (one.value.clone(), label)
                    })
                    .collect::<Vec<_>>();
                let this = cx.weak_entity();
                segments(at + 100, &values, &now, ui, move |by, window, cx| {
                    let _ = this.update(cx, |this, cx| this.create_turn_field(at, by, window, cx));
                })
            }
            _ => {
                let this = cx.weak_entity();
                let values = [("true", "On"), ("false", "Off")]
                    .map(|(value, label)| (value.to_string(), label.to_string()));
                segments(at + 100, &values, &now, ui, move |by, window, cx| {
                    let _ = this.update(cx, |this, cx| this.create_turn_field(at, by, window, cx));
                })
            }
        };
        let framed = own.input.is_some();
        let hint = if framed && now.is_empty() {
            String::new()
        } else {
            own.field.hint.clone()
        };
        let frame = Field {
            label: own.field.label.clone().into(),
            hint: hint.into(),
            wrong: sheet.wrong_id(&own.field.id, cx),
            required: own.field.required,
            active,
        };
        field(frame, control, framed, ui)
            .when(active && !sheet.suggestions.is_empty(), |field| {
                field.child(self.create_suggestions(sheet, ui, cx))
            })
            .into_any_element()
    }

    fn create_suggestions(
        &self,
        sheet: &CreateSheet,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = sheet
            .suggestions
            .iter()
            .enumerate()
            .map(|(index, one)| {
                let label = if one.label.is_empty() {
                    &one.value
                } else {
                    &one.label
                };
                row(
                    ("create-suggestion", index),
                    sheet.picked == Some(index),
                    true,
                    ui,
                )
                .children(one.icon.as_ref().map(|own| icon(own, label, ui)))
                .child(div().min_w_0().truncate().child(label.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right()
                        .text_size(rems(ui.size.small))
                        .opacity(0.8)
                        .child(one.about.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.create_accept(index, window, cx);
                }))
            })
            .collect::<Vec<_>>();
        div()
            .id("create-suggestions")
            .max_h(rems(ui.size.row * 6.5))
            .overflow_y_scroll()
            .outlined(&ui.palette)
            .border_color(ui.palette.hairline)
            .children(rows)
            .into_any_element()
    }
}

/// Turn a creator's label into a button verb, respecting the creator's own
/// label first (e.g. `"Clone"` -> `"Clone"`, `"Worktree"` -> `"Create worktree"`,
/// `"New repo"` -> `"Create repo"`).
pub(crate) fn confirm_verb(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return "Create".to_string();
    }
    let first = trimmed.split_whitespace().next().unwrap_or("");
    let verbs = [
        "create", "clone", "add", "make", "open", "start", "init", "generate", "import", "run",
        "connect", "install",
    ];
    if verbs.iter().any(|verb| first.eq_ignore_ascii_case(verb)) {
        return trimmed.to_string();
    }
    if let Some(rest) = trimmed
        .strip_prefix("New ")
        .or_else(|| trimmed.strip_prefix("new "))
    {
        return format!("Create {rest}");
    }
    let mut chars = trimmed.chars();
    let lower_first = chars
        .next()
        .map(|ch| ch.to_lowercase().to_string())
        .unwrap_or_default();
    format!("Create {lower_first}{}", chars.as_str())
}

#[cfg(test)]
mod tests {
    use super::confirm_verb;

    #[test]
    fn confirm_verb_respects_creator_labels() {
        assert_eq!(confirm_verb("Worktree"), "Create worktree");
        assert_eq!(confirm_verb("Scratch folder"), "Create scratch folder");
        assert_eq!(confirm_verb("New repo"), "Create repo");
        assert_eq!(confirm_verb("New repo on GitHub"), "Create repo on GitHub");
        assert_eq!(confirm_verb("Clone"), "Clone");
        assert_eq!(confirm_verb("Clone a repo"), "Clone a repo");
        assert_eq!(confirm_verb("Add host"), "Add host");
        assert_eq!(confirm_verb(""), "Create");
    }
}
