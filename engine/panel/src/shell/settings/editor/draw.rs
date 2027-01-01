//! Draw the form with what its values lead to, and the buttons that end it.

use super::{Edit, Editor};
use crate::{
    components::{glyph, problem_card, spinner, Button, Kind},
    shell::{
        form::{
            draw_fields,
            filled::{hear, Did, Filled},
            plan::Shape,
            recorder::IN_FORMS,
            words::count,
        },
        settings::rules::names,
    },
    theme::Shapes,
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, App, Context, Div, Entity, Window};
use gpui_component::{h_flex, v_flex};
use navgator_core::command::Command;

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        // What the values lead to stands below the field that decides it.
        let decides = self.fields.all.iter().rposition(|one| {
            one.plan.shape == Shape::Query || (one.plan.required && self.trial.is_some())
        });
        let decides = decides.unwrap_or(self.fields.all.len().saturating_sub(1));
        let fields = draw_fields(&self.fields, &hear(cx), &ui, cx, |at| {
            (at == decides).then(|| self.outcome(&ui, cx)).into_iter().flatten().collect()
        });
        let about = self.about.iter().map(|(name, all)| {
            div()
                .flex()
                .gap(rems(0.6))
                .text_size(rems(ui.size.small))
                .child(div().flex_none().w(rems(5.)).text_color(ui.palette.muted).child(*name))
                .child(div().rest().child(all.clone()))
        });
        v_flex()
            .id("form")
            .w_full()
            .gap(rems(0.6))
            // It is not the row around it that the user clicks.
            .on_click(|_, _, cx| cx.stop_propagation())
            .children(about)
            .children((self.is_draft && self.has_unsaved(cx)).then(|| {
                let text = "Not saved yet: these are your changes from before";
                div().small(&ui).text_color(ui.palette.accent).child(text)
            }))
            .children(fields)
            .children(self.problem.as_ref().map(|one| problem_card(one, None, None, None, &ui)))
            .children(self.has_buttons.then(|| self.buttons(&cx.entity(), cx)))
    }
}

/// What the values find, in one line, and what more there is to say.
fn finding(sign: AnyElement, text: String, more: String, ui: &Ui) -> AnyElement {
    let palette = ui.palette;
    let has_more = !more.is_empty();
    let texts = div()
        .rest()
        .child(div().font_weight(palette.strong()).child(text))
        .children(has_more.then(|| div().quiet(ui).child(more)));
    div()
        .px(rems(0.5))
        .py(rems(0.3))
        .flex()
        .gap(rems(0.5))
        .rounded(palette.corner())
        .border_1()
        .border_color(palette.hairline)
        .child(sign)
        .child(texts)
        .into_any_element()
}

impl Editor {
    fn outcome(&self, ui: &Ui, cx: &App) -> Option<AnyElement> {
        let look = glyph("\u{f002}", ui).text_color(ui.palette.accent).into_any_element();
        let Some(trial) = &self.trial else {
            let matches = self.matches.as_ref()?;
            let text = match matches.count {
                0 => "No item now".to_string(),
                some => count(some, "item"),
            };
            return Some(finding(look, text, names(matches), ui));
        };
        let sign = if trial.loading { spinner("trial", cx).into_any_element() } else { look };
        // The items of an entry that is there are not new, and nobody else
        // has them.
        let more = if self.edit.is_new() { trial.news() } else { String::new() };
        let problem = trial.problem.as_ref();
        let found = problem.is_none() || !trial.is_empty();
        let all = div()
            .down(0.4)
            .children(found.then(|| finding(sign, trial.found(), more, ui)))
            .children(problem.map(|problem| problem_card(problem, None, None, None, ui)));
        Some(all.into_any_element())
    }

    /// What ends the form. It stands below the fields, or in the footer of a dialog
    /// where it never scrolls away.
    pub fn buttons(&self, editor: &Entity<Self>, cx: &App) -> Div {
        let failed = self.trial.as_ref().is_some_and(|one| one.problem.is_some());
        let verb = match &self.edit {
            Edit::Lookup => None,
            Edit::Plugin(_) if self.fields.all.is_empty() => None,
            Edit::Plugin(_) => Some("Done"),
            Edit::NewPlugin => Some("Make it"),
            Edit::New(..) if failed => Some("Add it anyway"),
            Edit::New(..) => Some("Add"),
            _ => Some("Save"),
        };
        let there = matches!(self.edit, Edit::Entry(..));
        // What is saved already needs no way to cancel.
        let at_once = matches!(self.edit, Edit::Plugin(_)) && verb.is_some();
        let (remove, close, save) = (editor.clone(), editor.clone(), editor.clone());
        let discard = editor.clone();
        let discard = Button::of(Command::Discard, Kind::Plain)
            .within(IN_FORMS)
            .icon(None)
            .label("Discard")
            .off(!self.can_discard(cx))
            .on_click(move |_, window, cx| {
                discard.update(cx, |editor, cx| editor.discard(window, cx));
            });
        let remove = Button::of(Command::RemoveEntry, Kind::Plain)
            .within(IN_FORMS)
            .icon(None)
            .label("Remove")
            .on_click(move |_, _, cx| remove.update(cx, |editor, cx| editor.remove(cx)));
        let close = Button::of(Command::Back, Kind::Plain)
            .icon(None)
            .label(if verb.is_some() { "Close" } else { "Done" })
            .on_click(move |_, _, cx| close.update(cx, |editor, cx| editor.close(cx)));
        let save = verb.map(|verb| {
            Button::of(Command::Confirm, Kind::Primary)
                .within(self.fields.sends())
                .icon(None)
                .label(verb)
                .on_click(move |_, window, cx| {
                    save.update(cx, |editor, cx| editor.did(Did::Submit, window, cx));
                })
        });
        h_flex()
            .flex_1()
            .gap(rems(0.5))
            .children(there.then_some(remove))
            .children(verb.is_some().then_some(discard))
            .child(div().flex_1())
            .children((!at_once).then_some(close))
            .children(save)
    }
}
