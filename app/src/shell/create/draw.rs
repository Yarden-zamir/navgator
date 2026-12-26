//! Draw what the create sheet has besides its fields: the kinds.

use super::Kinds;
use crate::{
    components::{icon, Button, Kind},
    shell::{
        form::{Did, Filled, Form},
        Shell,
    },
    ui::Ui,
};
use gpui::{div, prelude::*, rems, Context, CursorStyle, Div, FontWeight};
use navgator_core::command::Command;

impl Shell {
    pub(in crate::shell) fn kinds_row(
        &self,
        form: &Form,
        kinds: &Kinds,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> Div {
        let palette = ui.palette;
        let pills = kinds.all.iter().enumerate().map(|(index, creator)| {
            let on = index == kinds.at;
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
                            .hover(move |style| style.bg(palette.raised).text_color(palette.ink))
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
                    this.choose_kind(index, true, window, cx);
                }))
        });
        let badge = kinds.detected.badge.filter(|_| !form.fields.all.is_empty());
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(rems(0.35))
            .children(pills.collect::<Vec<_>>())
            .children(badge.map(|badge| {
                div()
                    .text_size(rems(ui.size.small))
                    .text_color(palette.muted)
                    .child(format!("reads as: {badge}"))
            }))
    }

    /// The keys that a create sheet has more than a form.
    pub(in crate::shell) fn kind_hints(&self, form: &Form, cx: &Context<Self>) -> Vec<Button> {
        let Some(kinds) = &form.kinds else {
            return Vec::new();
        };
        let mut hints = Vec::new();
        let first = form.fields.active == 0;
        if kinds.all.len() > 1 && first {
            let next = (kinds.at + 1) % kinds.all.len();
            hints.push(
                Button::of(Command::Accept, Kind::Hint)
                    .label("Switch kind")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_kind(next, true, window, cx);
                    })),
            );
        }
        let more = (1..form.fields.all.len()).any(|at| form.fields.shows(at, cx));
        if more && first {
            // Down walks through the suggestions first, so it is no key for the
            // options while there are any.
            let options = if form.fields.suggestions.all.is_empty() {
                Button::of(Command::Down, Kind::Hint).label("Options")
            } else {
                Button::new("options", "Options", Kind::Hint)
            };
            hints.push(options.on_click(cx.listener(|this, _, window, cx| {
                this.did(Did::Go(1), window, cx);
            })));
        }
        hints
    }
}
