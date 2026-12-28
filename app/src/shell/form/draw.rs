//! Draw the fields of every form, and the card of a form above the panes.

use super::{
    fields::{Field, Fields},
    filled::{hear, Did, Hear},
    plan::{is_switch, Pair, Shape},
    recorder::{self, Ask},
    Form,
};
use crate::{
    components::{
        field as frame, glyph, icon, keycap, problem_card, row, spinner, Button, Dialog,
        Field as Frame, Kind,
    },
    shell::{cards::segments, settings::switch, Shell},
    theme::{Shapes, MONO},
    ui::Ui,
};
use gpui::{
    canvas, div, prelude::*, rems, AnyElement, App, Context, CursorStyle, Div, SharedString,
    Stateful,
};
use navgator_core::command::{Chord, Command};

/// Values of an item that a text can hold.
pub const VALUES: [&str; 5] = ["{path}", "{name}", "{url}", "{site}", "{id}"];

/// All fields that show. `after` puts something below a field.
pub fn all(
    fields: &Fields,
    hear: &Hear,
    ui: &Ui,
    cx: &App,
    mut after: impl FnMut(usize) -> Vec<AnyElement>,
) -> Vec<AnyElement> {
    let mut parts = Vec::new();
    for at in 0..fields.all.len() {
        if fields.shows(at, cx) {
            let active = at == fields.active;
            let part = div()
                .relative()
                .child(one(fields, at, hear, ui, cx))
                .children(active.then(|| follow(fields)));
            parts.push(part.into_any_element());
        }
        parts.extend(after(at));
    }
    parts
}

/// Scrolls until the field with the keyboard is in sight. Only the layout
/// knows where it is.
fn follow(fields: &Fields) -> impl IntoElement {
    let (wanted, scroll) = (fields.follow.clone(), fields.scroll.clone());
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

fn one(fields: &Fields, at: usize, hear: &Hear, ui: &Ui, cx: &App) -> AnyElement {
    let own = &fields.all[at];
    let active = at == fields.active;
    let control = match (&own.plan.shape, own.control()) {
        (Shape::Icon, Some(input)) => {
            let text = own.text(cx);
            let shown = navgator_core::config::icon(text.trim());
            div()
                .flex_1()
                .flex()
                .items_center()
                .gap(rems(0.3))
                .when(!text.trim().is_empty(), |line| {
                    line.child(icon(&shown, text.trim(), ui))
                })
                .child(div().flex_1().child(input))
                .into_any_element()
        }
        (_, Some(input)) => input.into_any_element(),
        // A switch says it all in one line.
        (Shape::One(all), _) if is_switch(all) => {
            return switch_line(own, at, active, hear, ui).into_any_element();
        }
        (Shape::One(all), _) => {
            let values = all.iter().enumerate();
            let values = values
                .map(|(index, (_, label))| (index.to_string(), label.to_string()))
                .collect::<Vec<_>>();
            let now = all.iter().position(|(value, _)| *value == own.value);
            let now = now.unwrap_or(0).to_string();
            let hear = hear.clone();
            segments(600 + at, &values, &now, ui, move |by, window, cx| {
                hear(Did::Turn(at, by), window, cx);
            })
        }
        (Shape::Many(all), _) => many(own, all, at, active, hear, ui),
        (Shape::Keys, _) => keys(fields, at, hear, ui),
        (Shape::Press, _) => return press(own, at, active, hear, ui).into_any_element(),
        _ => div().into_any_element(),
    };
    let taken = match &fields.asks {
        Some(Ask::Taken(taken)) if active && own.plan.shape == Shape::Keys => Some(taken),
        _ => None,
    };
    frame(
        Frame {
            label: own.plan.label.clone(),
            hint: own.plan.hint.clone(),
            wrong: fields.wrong(at, cx),
            required: own.plan.required,
            active,
        },
        control,
        own.input.is_some(),
        ui,
    )
    .children((own.plan.inserts && active).then(|| values(at, hear, ui)))
    .children(taken.map(|taken| {
        let (take, leave) = (hear.clone(), hear.clone());
        recorder::question(
            taken,
            Command::Confirm,
            Box::new(move |_, window, cx| take(Did::Press(at), window, cx)),
            Box::new(move |_, window, cx| leave(Did::Go(0), window, cx)),
            ui,
        )
    }))
    .children(active.then(|| suggestions(fields, hear, ui)).flatten())
    .into_any_element()
}

/// The names of the values, to click them into the text.
fn values(at: usize, hear: &Hear, ui: &Ui) -> Div {
    let palette = ui.palette;
    let chips = VALUES.into_iter().enumerate().map(|(index, name)| {
        let hear = hear.clone();
        div()
            .id(("insert-value", index))
            .px(rems(0.35))
            .rounded(palette.corner())
            .border_1()
            .border_color(palette.hairline)
            .font_family(MONO)
            .text_size(rems(ui.size.small))
            .text_color(palette.muted)
            .cursor(CursorStyle::PointingHand)
            .hover(move |style| style.border_color(palette.accent).text_color(palette.ink))
            .child(name)
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                hear(Did::Insert(at, name.to_string()), window, cx);
            })
    });
    div().flex().flex_wrap().gap(rems(0.25)).children(chips)
}

fn switch_line(own: &Field, at: usize, active: bool, hear: &Hear, ui: &Ui) -> Stateful<Div> {
    let palette = ui.palette;
    let on = own.value == true;
    let hear = hear.clone();
    div()
        .id(("form-switch", at))
        .py(rems(0.15))
        .flex()
        .items_center()
        .gap(rems(0.6))
        .rounded(palette.corner())
        .cursor(CursorStyle::PointingHand)
        .when(active, |line| line.bg(palette.raised))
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
            hear(Did::Turn(at, if on { 1 } else { -1 }), window, cx);
        })
}

/// Any of a few: each one is in or out.
fn many(own: &Field, all: &[Pair], at: usize, active: bool, hear: &Hear, ui: &Ui) -> AnyElement {
    let palette = ui.palette;
    let have = own.value.as_array().cloned().unwrap_or_default();
    let chips = all.iter().enumerate().map(|(index, (value, label))| {
        let on = have.contains(value);
        let hear = hear.clone();
        let sign = if on { "\u{f046}" } else { "\u{f096}" };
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
            .child(glyph(sign, ui).text_color(if on {
                palette.select_ink
            } else {
                palette.muted
            }))
            .child(label.clone())
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                hear(Did::Flip(at, index), window, cx);
            })
    });
    let chips = chips.collect::<Vec<_>>();
    div()
        .flex()
        .flex_wrap()
        .gap(rems(0.35))
        .children(chips)
        .into_any_element()
}

/// The keys of an action, and the recorder.
fn keys(fields: &Fields, at: usize, hear: &Hear, ui: &Ui) -> AnyElement {
    let palette = ui.palette;
    let own = &fields.all[at];
    let active = at == fields.active;
    let have = own.value.as_array().into_iter().flatten();
    let chords = have.filter_map(|key| key.as_str()?.parse::<Chord>().ok());
    let caps = chords.enumerate().map(|(index, chord)| {
        let hear = hear.clone();
        div()
            .flex()
            .items_center()
            .child(keycap(&chord, false, ui))
            .child(
                div()
                    .id(("drop-key", index))
                    .px(rems(0.2))
                    .text_color(palette.muted)
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |style| style.text_color(palette.error_ink))
                    .child("×")
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        hear(Did::Drop(at, index), window, cx);
                    }),
            )
    });
    let caps = caps.collect::<Vec<_>>();
    let press = hear.clone();
    let record = if active && fields.asks == Some(Ask::Press) {
        recorder::waiting(ui).into_any_element()
    } else {
        Button::new("record-key", "Record a key", Kind::Plain)
            .on(active)
            .on_click(move |_, window, cx| press(Did::Press(at), window, cx))
            .into_any_element()
    };
    div()
        .flex()
        .items_center()
        .gap(rems(0.4))
        .children(caps)
        .child(focused(record, active, ui))
        .into_any_element()
}

/// Something to do now. It is a stop of Tab like a field.
fn press(own: &Field, at: usize, active: bool, hear: &Hear, ui: &Ui) -> Div {
    let hear = hear.clone();
    let button = Button::new(
        SharedString::from(format!("press-{at}")),
        own.plan.label.clone(),
        Kind::Plain,
    )
    .on_click(move |_, window, cx| hear(Did::Press(at), window, cx));
    div()
        .flex()
        .items_center()
        .gap(rems(0.6))
        .child(focused(button.into_any_element(), active, ui))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(rems(ui.size.small))
                .text_color(ui.palette.muted)
                .child(own.plan.hint.clone()),
        )
}

/// A frame that says who has the keyboard, for what has no text field.
fn focused(control: AnyElement, active: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    div()
        // The frame lies outside of the line where the fields begin.
        .ml(rems(-0.22))
        .p(rems(0.1))
        .border_2()
        .rounded(palette.corner())
        .border_color(if active {
            palette.accent
        } else {
            gpui::transparent_black()
        })
        .child(control)
}

fn suggestions(fields: &Fields, hear: &Hear, ui: &Ui) -> Option<AnyElement> {
    let palette = ui.palette;
    let list = &fields.suggestions;
    if list.all.is_empty() {
        return None;
    }
    let shape = fields.field().map(|field| &field.plan.shape);
    if shape == Some(&Shape::Icon) {
        let signs = list.all.iter().enumerate().map(|(index, one)| {
            let hear = hear.clone();
            let on = list.picked == Some(index);
            div()
                .id(("sign", index))
                .size(rems(1.7))
                .flex()
                .items_center()
                .justify_center()
                .rounded(palette.corner())
                .border_1()
                .border_color(palette.hairline)
                .cursor(CursorStyle::PointingHand)
                .tooltip(crate::components::tip(one.label.clone(), None))
                .when(on, |cell| {
                    cell.bg(palette.select)
                        .border_color(palette.accent)
                        .text_color(palette.select_ink)
                })
                .child(glyph(one.value.clone(), ui))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    hear(Did::Accept(index), window, cx);
                })
        });
        let signs = signs.collect::<Vec<_>>();
        let cells = div().flex().flex_wrap().gap(rems(0.25)).children(signs);
        return Some(cells.into_any_element());
    }
    let rows = list.all.iter().enumerate().map(|(index, one)| {
        let label = if one.label.is_empty() {
            &one.value
        } else {
            &one.label
        };
        let hear = hear.clone();
        row(("suggestion", index), list.picked == Some(index), true, ui)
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
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                hear(Did::Accept(index), window, cx);
            })
    });
    let rows = rows.collect::<Vec<_>>();
    Some(
        div()
            .id("suggestions")
            .max_h(rems(ui.size.row * 7.))
            .overflow_y_scroll()
            .track_scroll(&list.scroll)
            .outlined(&palette)
            .border_color(palette.hairline)
            .children(rows)
            .into_any_element(),
    )
}

impl Shell {
    pub(in crate::shell) fn form_card(
        &self,
        form: &Form,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let hear = hear(cx);
        let mut kinds = form.kinds.as_ref().map(|kinds| {
            let row = self.kinds_row(form, kinds, ui, cx);
            row.into_any_element()
        });
        let fields = all(&form.fields, &hear, ui, cx, |at| {
            // The kinds stand right below the text that suggests one of them.
            kinds.take_if(|_| at == 0).into_iter().collect()
        });
        let running = form.running.and_then(|id| self.running(id));
        let result = form.outlook.result.clone();
        Dialog::new(
            form.title.clone(),
            if form.kinds.is_some() { 42. } else { 38. },
        )
        .note(form.note.clone())
        .child(
            div()
                .id("fields")
                .flex_shrink(1.)
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&form.fields.scroll)
                .p(rems(0.9))
                .flex()
                .flex_col()
                .gap(rems(0.75))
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
                    form.problem
                        .as_ref()
                        .map(|problem| problem_card(problem, form.item.as_ref(), None, ui)),
                )
                .children(running.map(|run| {
                    let last = run.messages.last().cloned().unwrap_or_default();
                    div()
                        .flex()
                        .items_center()
                        .gap(rems(0.5))
                        .child(spinner("form-runs", cx))
                        .child(last)
                })),
        )
        .footer(
            div()
                .flex_1()
                .flex()
                .items_center()
                .gap(rems(0.75))
                .children(self.kind_hints(form, cx)),
        )
        .footer(
            Button::of(Command::Back, Kind::Plain)
                .label("Cancel")
                .icon(None),
        )
        .footer(
            Button::of(Command::Confirm, Kind::Primary)
                .within(form.fields.sends())
                .label(if form.kinds.is_some() {
                    "Create"
                } else {
                    "Do it"
                })
                .icon(None)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
        )
        .into_any_element()
    }
}
