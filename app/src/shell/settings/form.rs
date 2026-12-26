//! Draw the form below a row.

use super::{
    controls::switch,
    editor::{Edit, Editor},
    fields::{Field, Shape},
    rules::names,
    words::count,
    Page,
};
use crate::{
    components::{
        field as frame, glyph, icon, problem_card, row, spinner, Button, Field as Frame, Kind,
    },
    shell::cards::segments,
    theme::Shapes,
    ui::Ui,
};
use gpui::{
    canvas, div, prelude::*, rems, AnyElement, Context, CursorStyle, Div, SharedString, Window,
};
use navgator_core::command::Command;

pub(super) fn draw(page: &Page, editor: &Editor, ui: &Ui, cx: &mut Context<Page>) -> AnyElement {
    let palette = ui.palette;
    // What the values lead to stands below the field that decides it.
    let decides = editor.fields.all.iter().rposition(|one| {
        one.plan.shape == Shape::Query || (one.plan.required && editor.trial.is_some())
    });
    let mut fields = Vec::new();
    for at in 0..editor.fields.all.len() {
        let active = at == editor.fields.active;
        fields.push(
            div()
                .relative()
                .child(field(editor, at, ui, cx))
                .children(active.then(|| follow(page)))
                .into_any_element(),
        );
        if Some(at) == decides || (decides.is_none() && at + 1 == editor.fields.all.len()) {
            fields.extend(found(editor, ui, cx).map(IntoElement::into_any_element));
        }
    }
    if editor.fields.all.is_empty() {
        fields.extend(found(editor, ui, cx).map(IntoElement::into_any_element));
    }
    let brought = match &editor.edit {
        Edit::Plugin(id) => page.brought(id),
        _ => Vec::new(),
    };
    div()
        .id("form")
        .cursor(CursorStyle::Arrow)
        // It is not the row that the user clicks.
        .on_click(|_, _, cx| cx.stop_propagation())
        .mt(rems(0.35))
        .mb(rems(0.35))
        .p(rems(0.75))
        .flex()
        .flex_col()
        .gap(rems(0.6))
        .bg(palette.surface)
        .outlined(&palette)
        .children(brought.into_iter().map(|(name, all)| {
            div()
                .flex()
                .gap(rems(0.6))
                .text_size(rems(ui.size.small))
                .child(
                    div()
                        .flex_none()
                        .w(rems(5.))
                        .text_color(palette.muted)
                        .child(name),
                )
                .child(div().flex_1().min_w_0().child(all))
        }))
        .children(fields)
        .children(
            editor
                .problem
                .as_ref()
                .map(|problem| problem_card(problem, None, None, ui)),
        )
        .child(buttons(editor, cx))
        .into_any_element()
}

/// Scrolls the rows until the field with the keyboard is in sight. Only the
/// layout knows where it is.
fn follow(page: &Page) -> impl IntoElement {
    let (wanted, scroll) = (page.follow.clone(), page.scroll.clone());
    canvas(
        move |field, window, _| {
            if !wanted.take() {
                return;
            }
            let view = scroll.bounds();
            let by = if field.bottom() > view.bottom() {
                view.bottom() - field.bottom()
            } else if field.top() < view.top() {
                view.top() - field.top()
            } else {
                return;
            };
            let mut offset = scroll.offset();
            offset.y += by;
            scroll.set_offset(offset);
            window.refresh();
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// What the values of now lead to.
fn found(editor: &Editor, ui: &Ui, cx: &mut Context<Page>) -> Option<Div> {
    let palette = ui.palette;
    let line = |sign: AnyElement, text: String, more: String| {
        div()
            .px(rems(0.5))
            .py(rems(0.3))
            .flex()
            .gap(rems(0.5))
            .rounded(palette.corner())
            .bg(palette.raised)
            .child(sign)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(palette.strong())
                            .child(SharedString::from(text)),
                    )
                    .when(!more.is_empty(), |texts| {
                        texts.child(
                            div()
                                .text_size(rems(ui.size.small))
                                .text_color(palette.muted)
                                .child(SharedString::from(more)),
                        )
                    }),
            )
    };
    if let Some(trial) = &editor.trial {
        let sign = if trial.loading {
            spinner("trial", cx).into_any_element()
        } else {
            glyph("\u{f002}", ui)
                .text_color(palette.accent)
                .into_any_element()
        };
        // The items of an entry that is there are not new, and nobody else has
        // them.
        let more = if editor.edit.is_new() {
            trial.news()
        } else {
            String::new()
        };
        let problem = trial.problem.as_ref();
        if let (Some(problem), true) = (problem, trial.is_empty()) {
            return Some(problem_card(problem, None, None, ui));
        }
        return Some(
            div()
                .flex()
                .flex_col()
                .gap(rems(0.4))
                .child(line(sign, trial.found(), more))
                .children(problem.map(|problem| problem_card(problem, None, None, ui))),
        );
    }
    let matches = editor.matches.as_ref()?;
    let when = editor.fields.all.iter();
    let when = when.clone().find(|one| one.plan.shape == Shape::Query)?;
    if when.text(cx).trim().is_empty() && when.plan.required {
        return None;
    }
    let text = match matches.count {
        0 => "No item now".to_string(),
        some => count(some, "item"),
    };
    let sign = glyph("\u{f002}", ui)
        .text_color(palette.accent)
        .into_any_element();
    Some(line(sign, text, names(matches)))
}

fn field(editor: &Editor, at: usize, ui: &Ui, cx: &mut Context<Page>) -> AnyElement {
    let own = &editor.fields.all[at];
    let active = at == editor.fields.active;
    let this = cx.weak_entity();
    let turn = move |by: isize, window: &mut Window, cx: &mut gpui::App| {
        let _ = this.update(cx, |this, cx| {
            if let Some(editor) = &mut this.editor {
                editor.fields.active = at;
            }
            this.turn_field(by, window, cx);
        });
    };
    let is_switch =
        |all: &[super::fields::Pair]| all.len() == 2 && all[0].0 == true && all[1].0 == false;
    let control = match (&own.plan.shape, own.control()) {
        (_, Some(input)) => input.into_any_element(),
        // A switch says it all in one line.
        (Shape::One(all), _) if is_switch(all) => return switch_line(own, at, active, turn, ui),
        (Shape::One(all), _) => {
            let values = all.iter().enumerate();
            let values = values
                .map(|(index, (_, label))| (index.to_string(), label.to_string()))
                .collect::<Vec<_>>();
            let now = all.iter().position(|(value, _)| *value == own.value);
            segments(600 + at, &values, &now.unwrap_or(0).to_string(), ui, turn)
        }
        (Shape::Many(all), _) => many(own, all, at, active, ui, cx),
        _ => div().into_any_element(),
    };
    let framed = own.input.is_some();
    let frame = frame(
        Frame {
            label: own.plan.label.clone(),
            hint: own.plan.hint.clone(),
            wrong: own.wrong(editor.fields.tried, cx),
            required: own.plan.required,
            active,
        },
        control,
        framed,
        ui,
    );
    frame
        .children(active.then(|| suggestions(editor, ui, cx)).flatten())
        .into_any_element()
}

fn switch_line(
    own: &Field,
    at: usize,
    active: bool,
    turn: impl Fn(isize, &mut Window, &mut gpui::App) + 'static,
    ui: &Ui,
) -> AnyElement {
    let palette = ui.palette;
    let on = own.value == true;
    div()
        .id(("form-switch", at))
        .flex()
        .items_center()
        .gap(rems(0.6))
        .cursor(CursorStyle::PointingHand)
        .child(switch(on, ui))
        .child(
            div()
                .text_size(rems(ui.size.small + 0.04))
                .when(active, |label| label.font_weight(palette.strong()))
                .child(own.plan.label.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(rems(ui.size.small))
                .text_color(palette.muted)
                .child(own.plan.hint.clone()),
        )
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            turn(if on { 1 } else { -1 }, window, cx);
        })
        .into_any_element()
}

/// Any of a few: each one is in or out.
fn many(
    own: &Field,
    all: &[super::fields::Pair],
    at: usize,
    active: bool,
    ui: &Ui,
    cx: &mut Context<Page>,
) -> AnyElement {
    let palette = ui.palette;
    let have = own.value.as_array().cloned().unwrap_or_default();
    div()
        .flex()
        .flex_wrap()
        .gap(rems(0.35))
        .children(all.iter().enumerate().map(|(index, (value, label))| {
            let on = have.contains(value);
            div()
                .id((SharedString::from(format!("many-{at}")), index))
                .h(rems(1.7))
                .px(rems(0.55))
                .flex()
                .items_center()
                .gap(rems(0.3))
                .text_size(rems(ui.size.small + 0.04))
                .outlined(&palette)
                .cursor(CursorStyle::PointingHand)
                .when(on, |chip| {
                    chip.bg(palette.select).text_color(palette.select_ink)
                })
                .when(active && index == own.at, |chip| {
                    chip.border_color(palette.accent)
                })
                .child(
                    glyph(if on { "\u{f046}" } else { "\u{f096}" }, ui).text_color(if on {
                        palette.select_ink
                    } else {
                        palette.muted
                    }),
                )
                .child(label.clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if let Some(editor) = &mut this.editor {
                        editor.fields.active = at;
                        editor.fields.all[at].flip(index);
                    }
                    this.field_changed(window, cx);
                    this.focus(window, cx);
                }))
        }))
        .into_any_element()
}

fn suggestions(editor: &Editor, ui: &Ui, cx: &mut Context<Page>) -> Option<Div> {
    let palette = ui.palette;
    let fields = &editor.fields;
    let lookup = editor.edit == Edit::Lookup;
    if fields.suggestions.is_empty() {
        return lookup.then(|| {
            div()
                .text_size(rems(ui.size.small))
                .text_color(palette.muted)
                .child("Nothing hidden has this name")
        });
    }
    let rows = fields.suggestions.iter().enumerate().map(|(index, one)| {
        let label = if one.label.is_empty() {
            &one.value
        } else {
            &one.label
        };
        row(
            ("setting-option", index),
            fields.picked == Some(index),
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
            this.accept(index, window, cx);
        }))
    });
    Some(
        div()
            .overflow_hidden()
            .outlined(&palette)
            .border_color(palette.hairline)
            .children(rows.collect::<Vec<_>>()),
    )
}

fn buttons(editor: &Editor, cx: &mut Context<Page>) -> Div {
    let failed = editor
        .trial
        .as_ref()
        .is_some_and(|one| one.problem.is_some());
    let verb = match &editor.edit {
        Edit::Lookup => None,
        Edit::NewPlugin => Some("Make it"),
        edit if edit.is_new() && failed => Some("Add it anyway"),
        edit if edit.is_new() => Some("Add"),
        _ => Some("Save"),
    };
    let remove = editor.edit.entry().is_some_and(|(_, at)| at.is_some());
    div()
        .flex()
        .items_center()
        .gap(rems(0.5))
        .children(remove.then(|| {
            Button::new("form-remove", "Remove", Kind::Plain).on_click(cx.listener(
                |this, _, window, cx| {
                    cx.stop_propagation();
                    if let Some(act) = this.row().and_then(|row| row.remove.clone()) {
                        act(this, window, cx);
                    }
                    this.focus(window, cx);
                },
            ))
        }))
        .child(div().flex_1())
        .child(
            Button::of(Command::Back, Kind::Plain)
                .icon(None)
                .label(if verb.is_some() { "Cancel" } else { "Done" })
                .on_click(cx.listener(|this, _, window, cx| {
                    this.leave_editor(cx);
                    this.focus(window, cx);
                })),
        )
        .children(verb.map(|verb| {
            Button::of(Command::Confirm, Kind::Primary)
                .icon(None)
                .label(verb)
                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx)))
        }))
}
