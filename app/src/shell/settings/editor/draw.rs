//! Draw the form with what its values lead to, and the buttons that end it.

use super::{Edit, Editor, EditorEvent};
use crate::{
    components::{glyph, problem_card, spinner, Button, Kind},
    shell::{
        form::{
            draw_fields,
            filled::{hear, Did, Filled},
            plan::Shape,
            words::count,
        },
        settings::rules::names,
    },
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, App, Context, Div, Entity, SharedString, Window};
use navgator_core::command::Command;

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let palette = ui.palette;
        let hear = hear(cx);
        // What the values lead to stands below the field that decides it.
        let decides = self.fields.all.iter().rposition(|one| {
            one.plan.shape == Shape::Query || (one.plan.required && self.trial.is_some())
        });
        let last = self.fields.all.len().saturating_sub(1);
        let fields = draw_fields(&self.fields, &hear, &ui, cx, |at| {
            let here = at == decides.unwrap_or(last);
            here.then(|| self.outcome(&ui, cx))
                .into_iter()
                .flatten()
                .collect()
        });
        let about = self.about.iter().map(|(name, all)| {
            div()
                .flex()
                .gap(rems(0.6))
                .text_size(rems(ui.size.small))
                .child(
                    div()
                        .flex_none()
                        .w(rems(5.))
                        .text_color(palette.muted)
                        .child(*name),
                )
                .child(div().flex_1().min_w_0().child(all.clone()))
        });
        let about = about.collect::<Vec<_>>();
        let problem = self.problem.as_ref();
        div()
            .id("form")
            .w_full()
            .flex()
            .flex_col()
            .gap(rems(0.6))
            // It is not the row around it that the user clicks.
            .on_click(|_, _, cx| cx.stop_propagation())
            .children(about)
            .children(fields)
            .children(problem.map(|problem| problem_card(problem, None, None, &ui)))
            .children(self.has_buttons.then(|| self.buttons(&cx.entity())))
    }
}

impl Editor {
    fn outcome(&self, ui: &Ui, cx: &App) -> Option<AnyElement> {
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
        let look = || glyph("\u{f002}", ui).text_color(palette.accent);
        if let Some(trial) = &self.trial {
            let sign = if trial.loading {
                spinner("trial", cx).into_any_element()
            } else {
                look().into_any_element()
            };
            // The items of an entry that is there are not new, and nobody else
            // has them.
            let more = if self.edit.is_new() {
                trial.news()
            } else {
                String::new()
            };
            let problem = trial.problem.as_ref();
            let found = problem.is_none() || !trial.is_empty();
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems(0.4))
                    .children(found.then(|| line(sign, trial.found(), more)))
                    .children(problem.map(|problem| problem_card(problem, None, None, ui)))
                    .into_any_element(),
            );
        }
        let matches = self.matches.as_ref()?;
        let text = match matches.count {
            0 => "No item now".to_string(),
            some => count(some, "item"),
        };
        let more = names(matches);
        Some(line(look().into_any_element(), text, more).into_any_element())
    }

    /// What ends the form. It stands below the fields, or in the footer of a dialog
    /// where it never scrolls away.
    pub fn buttons(&self, editor: &Entity<Self>) -> Div {
        let failed = self.trial.as_ref().is_some_and(|one| one.problem.is_some());
        let verb = match &self.edit {
            Edit::Lookup => None,
            Edit::NewPlugin => Some("Make it"),
            edit if edit.is_new() && failed => Some("Add it anyway"),
            edit if edit.is_new() => Some("Add"),
            _ => Some("Save"),
        };
        let there = self.edit.entry().is_some_and(|(_, at)| at.is_some());
        let (remove, close, save) = (editor.clone(), editor.clone(), editor.clone());
        div()
            .flex_1()
            .flex()
            .items_center()
            .gap(rems(0.5))
            .children(there.then(|| {
                Button::new("form-remove", "Remove", Kind::Plain)
                    .on_click(move |_, _, cx| remove.update(cx, |editor, cx| editor.remove(cx)))
            }))
            .child(div().flex_1())
            .child(
                Button::of(Command::Back, Kind::Plain)
                    .icon(None)
                    .label(if verb.is_some() { "Cancel" } else { "Done" })
                    .on_click(move |_, _, cx| {
                        close.update(cx, |_, cx| cx.emit(EditorEvent::Closed))
                    }),
            )
            .children(verb.map(|verb| {
                Button::of(Command::Confirm, Kind::Primary)
                    .within(self.fields.sends())
                    .icon(None)
                    .label(verb)
                    .on_click(move |_, window, cx| {
                        save.update(cx, |editor, cx| editor.did(Did::Submit, window, cx));
                    })
            }))
    }
}
