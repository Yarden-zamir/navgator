//! Draw what a row has on its right side or below it: choices, switches, keys
//! and the themes.

use super::{
    keymap::Recording,
    parts::{Act, Control, Row},
    Page,
};
use crate::{
    components::{keycap, Button, Kind},
    shell::{
        cards::{sample, segments},
        form::recorder,
    },
    theme::Palette,
    ui::Ui,
};
use gpui::{
    div, prelude::*, px, rems, AnyElement, App, ClickEvent, Context, CursorStyle, Div,
    SharedString, Window,
};
use gpui_component::{h_flex, v_flex};
use navgator_core::command::Command;

/// Small and muted, for what explains something else.
pub fn quiet(ui: &Ui) -> Div {
    div().text_size(rems(ui.size.small)).text_color(ui.palette.muted)
}

/// A click that does this with the row at `at`.
pub(super) fn does(
    at: usize,
    act: &Act,
    cx: &Context<Page>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let (act, page) = (act.clone(), cx.weak_entity());
    move |_, window, cx| {
        let _ = page.update(cx, |page, cx| page.press(at, &act, window, cx));
    }
}

pub fn button(
    name: &str,
    label: impl Into<SharedString>,
    at: usize,
    act: &Act,
    cx: &Context<Page>,
) -> Button {
    Button::new(format!("{name}-{at}"), label, Kind::Plain).on_click(does(at, act, cx))
}

impl Page {
    pub(super) fn control(
        &self,
        at: usize,
        row: &Row,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = ui.palette;
        Some(match &row.control {
            Control::None | Control::Themes | Control::Fold { .. } => return None,
            Control::Choice { all, on } => {
                let labels = all.iter().map(|(label, _)| label.clone()).collect::<Vec<_>>();
                let (all, on, page) = (all.clone(), *on, cx.weak_entity());
                let turn = move |by: isize, window: &mut Window, cx: &mut App| {
                    let act = &all[on.saturating_add_signed(by)].1;
                    let _ = page.update(cx, |page, cx| page.press(at, act, window, cx));
                };
                let all = segments(300 + at, &labels, Some(on), None, ui, turn);
                div().flex_none().child(all).into_any_element()
            }
            Control::Switch { on, turn } => {
                switch(*on, ui).id(("switch", at)).on_click(does(at, turn, cx)).into_any_element()
            }
            Control::Step { text, less, more } => h_flex()
                .flex_none()
                .gap(rems(0.3))
                .child(button("less", "−", at, less, cx))
                .child(div().w(rems(2.2)).flex().justify_center().child(text.clone()))
                .child(button("more", "+", at, more, cx))
                .into_any_element(),
            Control::Button(label) => {
                let act = row.enter.as_ref()?;
                let button = match at == self.at && self.picked.is_none() && self.editor.is_none() {
                    // The key that does it now.
                    true => Button::of(Command::MenuPick, Kind::Plain)
                        .within(recorder::IN_SETTINGS)
                        .icon(None)
                        .label(label.clone())
                        .on_click(does(at, act, cx)),
                    false => button("button", label.clone(), at, act, cx),
                };
                button.into_any_element()
            }
            Control::Keys(_) if at == self.at && self.waits() => {
                recorder::waiting(ui).into_any_element()
            }
            Control::Keys(keys) => {
                let caps = keys.iter().enumerate().map(|(index, key)| {
                    let remove = key.remove.as_ref().filter(|_| at == self.at);
                    let remove = remove.map(|act| {
                        div()
                            .id(SharedString::from(format!("unbind-{at}-{index}")))
                            .px(rems(0.2))
                            .text_color(palette.muted)
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |style| style.text_color(palette.error_ink))
                            .child("×")
                            .on_click(does(at, act, cx))
                    });
                    h_flex().child(keycap(&key.chord, false, ui)).children(remove)
                });
                h_flex().flex_none().gap(rems(0.3)).children(caps).into_any_element()
            }
        })
    }

    /// Small drawings of all themes. The page shows the chosen one.
    pub(super) fn theme_tiles(&self, at: usize, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let palette = ui.palette;
        let now = self.theme_at();
        let tiles = self.themes.all.iter().enumerate().map(|(index, theme)| {
            let on = index == now;
            let name = div()
                .truncate()
                .text_size(rems(ui.size.small + 0.04))
                .when(on, |name| name.font_weight(palette.strong()))
                .child(theme.name.clone());
            v_flex()
                .id(("theme-tile", index))
                .w(rems(8.3))
                .p(rems(0.14))
                .gap(rems(0.25))
                .border_2()
                .border_color(if on { palette.accent } else { gpui::transparent_black() })
                .rounded(palette.card_corner())
                .cursor(CursorStyle::PointingHand)
                .child(sample(&Palette::new(theme, palette.dark)))
                .child(name)
                .on_click(does(
                    at,
                    &super::parts::act(move |page, cx| page.use_theme(index, cx)),
                    cx,
                ))
        });
        div().pt(rems(0.3)).flex().flex_wrap().gap(rems(0.25)).children(tiles)
    }

    /// The key that the user pressed belongs to something else.
    pub(super) fn taken(&self, ui: &Ui, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Recording::Taken { taken, .. }) = &self.recording else {
            return None;
        };
        let answer = |yes: bool| {
            Box::new(cx.listener(move |page, _: &ClickEvent, window, cx| {
                page.answer(yes, cx);
                page.focus(window, cx);
                cx.notify();
            }))
        };
        Some(recorder::question(taken, Command::MenuPick, answer(true), answer(false), ui))
    }
}

/// On or off, readable without colors: the knob moves and the track fills.
pub fn switch(on: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    let round = |size: f32| px(if palette.mono { 0. } else { size * ui.rem });
    let (track, knob) = match on {
        true => (palette.accent, palette.accent_ink),
        false => (palette.surface, palette.muted),
    };
    h_flex()
        .flex_none()
        .w(rems(2.1))
        .h(rems(1.15))
        .p(rems(0.13))
        .when(on, |track| track.justify_end())
        .rounded(round(0.6))
        .border(palette.edge())
        .border_color(if on && !palette.cards { palette.accent } else { palette.line })
        .bg(track)
        .cursor(CursorStyle::PointingHand)
        .child(div().size(rems(0.68)).rounded(round(0.4)).bg(knob))
}
