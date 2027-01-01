//! Draw the fields of every form, and the card of a form above the panes.

use super::{
    fields::{Field, Fields},
    filled::{hear, Did, Filled, Hear},
    plan::{is_switch, Pair, Shape},
    recorder::{self, Ask},
    Form,
};
use crate::{
    components::{
        field as frame, glyph, held, held_key, icon, keycap, problem_card, row, segments, spinner,
        stepper, switch, tip, Button, Dialog, Field as Frame, Kind,
    },
    shell::{cards::leave, Shell},
    theme::Shapes,
    ui::Ui,
};
use gpui::{
    canvas, div, prelude::*, rems, AnyElement, App, Context, CursorStyle, Div, SharedString,
    Stateful,
};
use navgator_core::{
    command::{Chord, Command, Mods},
    config,
};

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
    .cover()
}

fn one(fields: &Fields, at: usize, hear: &Hear, ui: &Ui, cx: &App) -> AnyElement {
    let own = &fields.all[at];
    let active = at == fields.active;
    let control = match (&own.plan.shape, own.control()) {
        (Shape::Icon, Some(input)) => {
            let text = own.text(cx);
            let text = text.trim();
            let shown = (!text.is_empty()).then(|| icon(&config::icon(text), text, ui));
            let line = div().flex_1().across(0.3).children(shown);
            line.child(div().flex_1().child(input)).into_any_element()
        }
        (Shape::Picked, Some(input)) => picked(own, at, input, hear, ui).into_any_element(),
        (_, Some(input)) => input.into_any_element(),
        // A switch says it all in one line.
        (Shape::One(all), _) if is_switch(all) => {
            return switch_line(own, at, active, hear, ui).into_any_element();
        }
        (Shape::One(all), _) => {
            let labels = all.iter().map(|(_, label)| label.clone()).collect::<Vec<_>>();
            let now = all.iter().position(|(value, _)| *value == own.value);
            let now = now.unwrap_or(0);
            let (line, wide) = match own.plan.columns {
                0 => (labels.len().max(1), None),
                some => (some, Some(7.)),
            };
            let lines = labels.chunks(line).enumerate().map(|(row, labels)| {
                let (hear, first) = (hear.clone(), row * line);
                let here = now.checked_sub(first).filter(|at| *at < labels.len());
                let id = 600 + at + 1000 * (row + 1);
                segments(id, labels, here, wide, ui, move |to, window, cx| {
                    let by = (first + to) as isize - now as isize;
                    hear.tell(Did::Turn(at, by), window, cx);
                })
            });
            div().down(0.2).children(lines).into_any_element()
        }
        (Shape::Step { .. }, _) => steps(own, at, hear).into_any_element(),
        (Shape::Many(all), _) => many(own, all, at, active, hear, ui).into_any_element(),
        (Shape::Keys | Shape::Pressed, _) => keys(fields, at, hear, ui).into_any_element(),
        (Shape::Press, _) => return press(own, at, active, hear, ui).into_any_element(),
        _ => div().into_any_element(),
    };
    // A text field has its own frame, and the keys and the chips show where they
    // are.
    let control = match own.plan.shape {
        Shape::One(_) | Shape::Step { .. } => {
            div().flex().child(focused(control, active, ui)).into_any_element()
        }
        _ => control,
    };
    let taken = match &fields.asks {
        Some(Ask::Taken(taken)) if active && own.plan.shape == Shape::Keys => Some(taken),
        _ => None,
    };
    let about = Frame {
        label: own.plan.label.clone(),
        hint: own.plan.hint.clone(),
        wrong: fields.wrong(at, cx),
        required: own.plan.required,
        active,
    };
    frame(about, control, own.input.is_some(), ui)
        .children((own.plan.inserts && active).then(|| values(at, hear, ui)))
        .children(taken.map(|taken| {
            let take = Box::new(hear.on(Did::Press(at)));
            let leave = Box::new(hear.on(Did::Go(0)));
            recorder::question(taken, Command::Confirm, take, leave, ui)
        }))
        .children(active.then(|| suggestions(fields, hear, ui)).flatten())
        .into_any_element()
}

/// Quiet words in the rest of a line.
fn aside(text: &SharedString, ui: &Ui) -> Div {
    div().rest().quiet(ui).child(text.clone())
}

/// The names of the values, to click them into the text.
fn values(at: usize, hear: &Hear, ui: &Ui) -> Div {
    let palette = ui.palette;
    let chip = |(index, name): (usize, &'static str)| {
        div()
            .id(("insert-value", index))
            .px(rems(0.35))
            .rounded(palette.corner())
            .border_1()
            .border_color(palette.hairline)
            .code()
            .quiet(ui)
            .cursor(CursorStyle::PointingHand)
            .hover(move |style| style.border_color(palette.accent).text_color(palette.ink))
            .child(name)
            .on_click(hear.on(Did::Insert(at, name.to_string())))
    };
    let chips = VALUES.into_iter().enumerate().map(chip);
    div().wrap(0.25).children(chips)
}

fn switch_line(own: &Field, at: usize, active: bool, hear: &Hear, ui: &Ui) -> Stateful<Div> {
    let palette = ui.palette;
    let on = own.value == true;
    let label = div()
        .text_size(rems(ui.size.small + 0.04))
        .when(active, |label| label.font_weight(palette.strong()))
        .child(own.plan.label.clone());
    div()
        .id(("form-switch", at))
        .py(rems(0.15))
        .across(0.6)
        .rounded(palette.corner())
        .cursor(CursorStyle::PointingHand)
        .when(active, |line| line.bg(palette.raised))
        .child(switch(on, ui))
        .child(label)
        .child(aside(&own.plan.hint, ui))
        .on_click(hear.on(Did::Turn(at, if on { 1 } else { -1 })))
}

/// A number with a step to each side.
fn steps(own: &Field, at: usize, hear: &Hear) -> Div {
    let now = match &own.value {
        serde_json::Value::Null => "Auto".to_string(),
        value => value.to_string(),
    };
    let step = |by| hear.on(Did::Turn(at, by));
    stepper(at, now, 3.2, step(-1), step(1))
}

/// Any of a few: each one is in or out.
fn many(own: &Field, all: &[Pair], at: usize, active: bool, hear: &Hear, ui: &Ui) -> Div {
    let palette = ui.palette;
    let have = own.value.as_array().map(Vec::as_slice).unwrap_or_default();
    let chip = |(index, (value, label)): (usize, &Pair)| {
        let on = have.contains(value);
        let (sign, ink) = match on {
            true => ("\u{f046}", palette.select_ink),
            false => ("\u{f096}", palette.muted),
        };
        div()
            .id((SharedString::from(format!("many-{at}")), index))
            .h(rems(1.7))
            .px(rems(0.55))
            .across(0.3)
            .text_size(rems(ui.size.small + 0.04))
            .outlined(&palette)
            .cursor(CursorStyle::PointingHand)
            .when(on, |chip| chip.bg(palette.select).text_color(ink))
            .when(active && index == own.at, |chip| chip.border_color(palette.accent))
            .child(glyph(sign, ui).text_color(ink))
            .child(label.clone())
            .on_click(hear.on(Did::Flip(at, index)))
    };
    div().wrap(0.35).children(all.iter().enumerate().map(chip))
}

/// What is in the list, and the text that finds more.
fn picked(own: &Field, at: usize, input: Div, hear: &Hear, ui: &Ui) -> Div {
    let palette = ui.palette;
    let have = own.value.as_array().into_iter().flatten().filter_map(serde_json::Value::as_str);
    let chip = |(index, name): (usize, &str)| {
        let name = div().small(ui).text_color(palette.ink).child(name.to_string());
        let drop = (
            (SharedString::from(format!("drop-{at}")), index).into(),
            hear.on(Did::Drop(at, index)),
        );
        held(name, Some(drop), ui).pl(rems(0.35)).outlined(&palette).bg(palette.raised)
    };
    let chips = have.enumerate().map(chip).collect::<Vec<_>>();
    div()
        .w_full()
        .across(0.35)
        .flex_wrap()
        .when(!chips.is_empty(), |line| line.py(rems(0.15)))
        .children(chips)
        .child(div().flex_1().min_w(rems(9.)).child(input))
}

/// Some keys, and the recorder.
fn keys(fields: &Fields, at: usize, hear: &Hear, ui: &Ui) -> Div {
    let active = at == fields.active;
    let have = fields.all[at].value.as_array().into_iter().flatten();
    let chords = have.filter_map(|key| key.as_str()?.parse::<Chord>().ok());
    let cap = |(index, chord): (usize, Chord)| {
        let id = (SharedString::from(format!("drop-key-{at}")), index);
        let drop = (id.into(), hear.on(Did::Drop(at, index)));
        held_key(&chord, Some(drop), ui)
    };
    let pressed = fields.all[at].plan.shape == Shape::Pressed;
    let waits = active && fields.asks == Some(Ask::Press);
    let words = |text: &'static str| div().quiet(ui).child(text);
    // Every key is a value here, so none of them can be the way out.
    let help = match fields.all[at].value.as_array() {
        _ if !pressed || !active => None,
        _ if waits => {
            let stop = Button::new(format!("stop-key-{at}"), "Stop", Kind::Plain);
            let stop = stop.on_click(hear.on(Did::Press(at)));
            Some(
                div()
                    .across(0.5)
                    .child(stop)
                    .child(words("One key, also Esc, and it stops by itself")),
            )
        }
        Some(all) if !all.is_empty() => {
            let back = Chord { mods: Mods::default(), key: "backspace".to_string() };
            Some(
                div()
                    .across(0.3)
                    .child(keycap(&back, false, ui))
                    .child(words("takes the last one out")),
            )
        }
        _ => None,
    };
    let record = if waits {
        recorder::waiting(ui).into_any_element()
    } else {
        let record = Button::new(format!("record-key-{at}"), "Record a key", Kind::Plain);
        let record = record.on(active);
        record.on_click(hear.on(Did::Press(at))).into_any_element()
    };
    div()
        .across(0.4)
        .flex_wrap()
        .children(chords.enumerate().map(cap))
        .child(focused(record, active, ui))
        .children(help)
}

/// Something to do now. It is a stop of Tab like a field.
fn press(own: &Field, at: usize, active: bool, hear: &Hear, ui: &Ui) -> Div {
    let button = Button::new(format!("press-{at}"), own.plan.label.clone(), Kind::Plain);
    let button = button.on_click(hear.on(Did::Press(at)));
    div().across(0.6).child(focused(button, active, ui)).child(aside(&own.plan.hint, ui))
}

/// A frame that says who has the keyboard, for what has no text field.
fn focused(control: impl IntoElement, active: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    div()
        // The frame lies outside of the line where the fields begin.
        .ml(rems(-0.22))
        .p(rems(0.1))
        .border_2()
        .rounded(palette.corner())
        .border_color(if active { palette.accent } else { gpui::transparent_black() })
        .child(control)
}

fn suggestions(fields: &Fields, hear: &Hear, ui: &Ui) -> Option<AnyElement> {
    let palette = ui.palette;
    let list = &fields.suggestions;
    let all = list.all.iter().enumerate();
    if list.all.is_empty() {
        return None;
    }
    if fields.field().is_some_and(|field| field.plan.shape == Shape::Icon) {
        let cells = all.map(|(index, one)| {
            div()
                .id(("sign", index))
                .size(rems(1.7))
                .middle()
                .rounded(palette.corner())
                .border_1()
                .border_color(palette.hairline)
                .cursor(CursorStyle::PointingHand)
                .tooltip(tip(one.label.clone(), None))
                .when(list.picked == Some(index), |cell| {
                    cell.bg(palette.select)
                        .border_color(palette.accent)
                        .text_color(palette.select_ink)
                })
                .child(glyph(one.value.clone(), ui))
                .on_click(hear.on(Did::Accept(index)))
        });
        let cells = div().wrap(0.25).children(cells);
        return Some(cells.into_any_element());
    }
    let rows = all.map(|(index, one)| {
        let label = if one.label.is_empty() { &one.value } else { &one.label };
        let about = div().rest().truncate().text_right().small(ui).opacity(0.8);
        row(("suggestion", index), list.picked == Some(index), true, ui)
            .children(one.icon.as_ref().map(|own| icon(own, label, ui)))
            .child(div().min_w_0().truncate().child(label.clone()))
            .child(about.child(one.about.clone()))
            .on_click(hear.on(Did::Accept(index)))
    });
    let rows = div()
        .id("suggestions")
        .max_h(rems(ui.size.row * 7.))
        .overflow_y_scroll()
        .track_scroll(&list.scroll)
        .outlined(&palette)
        .border_color(palette.hairline)
        .children(rows);
    Some(rows.into_any_element())
}

impl Shell {
    pub(in crate::shell) fn form_card(
        &self,
        form: &Form,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let mut kinds = form.kinds.as_ref().map(|kinds| self.kinds_row(kinds, ui, cx));
        let fields = all(&form.fields, &hear(cx), ui, cx, |at| {
            // The kinds stand right below the text that suggests one of them.
            let kinds = kinds.take_if(|_| at == 0);
            kinds.map(IntoElement::into_any_element).into_iter().collect()
        });
        let result = Some(&form.outlook.result).filter(|result| !result.is_empty());
        let result = result.map(|result| {
            let path = self.host.world().show_path(result);
            div()
                .across(0.4)
                .pad(0.5, 0.3)
                .rounded(palette.corner())
                .bg(palette.raised)
                .code()
                .quiet(ui)
                .child("→")
                .child(div().min_w_0().truncate().child(path))
        });
        let problem = form.problem.as_ref();
        let problem =
            problem.map(|problem| problem_card(problem, form.job.item.as_ref(), None, ui));
        let run = form.running.and_then(|id| self.runs.get(&id));
        let running = run.map(|run| {
            let last = run.tasks.first().and_then(|task| task.messages.last());
            let last = last.cloned().unwrap_or_default();
            div().across(0.5).child(spinner("form-runs", cx)).child(last)
        });
        let page = div()
            .id("fields")
            .flex_shrink(1.)
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&form.fields.scroll)
            .p(rems(0.9))
            .down(0.75)
            .children(fields)
            .children(result)
            .children(problem)
            .children(running);
        let (width, does) = if form.kinds.is_some() { (42., "Create") } else { (38., "Do it") };
        let hints = div().flex_1().across(0.75).children(self.kind_hints(form, cx));
        let send = Button::of(Command::Confirm, Kind::Primary)
            .within(form.fields.sends())
            .label(does)
            .icon(None)
            .on_click(cx.listener(|this, _, window, cx| {
                this.did(Did::Submit, window, cx);
            }));
        Dialog::new(form.title.clone(), width)
            .note(form.job.name())
            .child(page)
            .footer(hints)
            .footer(leave("Cancel"))
            .footer(send)
            .into_any_element()
    }
}
