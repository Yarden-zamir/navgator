//! Draw what the create sheet has besides its fields: the kinds.

use super::Kinds;
use crate::{
    components::{icon, Button, Kind},
    shell::{
        form::{Did, Filled, Form},
        Shell,
    },
    theme::Shapes,
    ui::Ui,
};
use gpui::{div, prelude::*, rems, Context, CursorStyle, Div, FontWeight};
use navgator_core::command::Command;

impl Shell {
    pub(in crate::shell) fn kinds_row(&self, kinds: &Kinds, ui: &Ui, cx: &Context<Self>) -> Div {
        let palette = ui.palette;
        let pills = kinds.all.iter().enumerate().map(|(index, creator)| {
            div()
                .id(("create-kind", index))
                .h(rems(1.75))
                .px(rems(0.55))
                .across(0.35)
                .rounded(palette.corner())
                .border(palette.edge())
                .text_size(rems(ui.size.small + 0.04))
                .cursor(CursorStyle::PointingHand)
                .map(|pill| match index == kinds.at {
                    true => pill
                        .bg(palette.select)
                        .border_color(palette.accent)
                        .text_color(palette.select_ink)
                        .font_weight(FontWeight::BOLD),
                    false => pill
                        .bg(palette.surface)
                        .border_color(palette.line)
                        .text_color(palette.muted)
                        .hover(move |style| style.bg(palette.raised).text_color(palette.ink)),
                })
                .children(creator.icon.as_ref().map(|own| icon(own, &creator.label, ui)))
                .child(creator.label.clone())
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.choose_kind(index, true, window, cx);
                }))
        });
        let badge = kinds.detected.badge;
        let badge = badge.map(|badge| div().quiet(ui).child(format!("reads as: {badge}")));
        div().across(0.35).flex_wrap().children(pills).children(badge)
    }

    /// The keys that a create sheet has more than a form.
    pub(in crate::shell) fn kind_hints(&self, form: &Form, cx: &Context<Self>) -> Vec<Button> {
        let fields = &form.fields;
        let kinds = form.kinds.as_ref().filter(|_| fields.active == 0);
        let Some(kinds) = kinds else { return Vec::new() };
        let next = (kinds.at + 1) % kinds.all.len();
        let switch = (kinds.all.len() > 1).then(|| {
            Button::of(Command::Accept, Kind::Hint).label("Switch kind").on_click(
                cx.listener(move |this, _, window, cx| this.choose_kind(next, true, window, cx)),
            )
        });
        let more = (1..fields.all.len()).any(|at| fields.shows(at, cx)).then(|| {
            // Down walks through the suggestions first, so it is no key for the
            // options while there are any.
            let options = match fields.suggestions.all.is_empty() {
                true => Button::of(Command::Down, Kind::Hint).label("Options"),
                false => Button::new("options", "Options", Kind::Hint),
            };
            options.on_click(cx.listener(|this, _, window, cx| {
                this.did(Did::Go(1), window, cx);
            }))
        });
        switch.into_iter().chain(more).collect()
    }
}
