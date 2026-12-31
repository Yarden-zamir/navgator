//! Draw what a row has on its right side or below it: choices, switches, keys
//! and the themes.

use super::{
    keymap::Recording,
    parts::{act, Act, Control, Row},
    Page,
};
use crate::{
    components::{held_key, segments, stepper, switch, theme_tile, Button, Kind},
    shell::form::recorder,
    ui::Ui,
};
use gpui::{
    div, prelude::*, rems, AnyElement, App, ClickEvent, Context, Div, SharedString, Window,
};
use gpui_component::h_flex;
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
            Control::Step { text, less, more } => {
                let (less, more) = (does(at, less, cx), does(at, more, cx));
                stepper(at, text.clone(), 2.2, less, more).flex_none().into_any_element()
            }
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
                        let id = SharedString::from(format!("unbind-{at}-{index}"));
                        (id.into(), does(at, act, cx))
                    });
                    held_key(&key.chord, remove, ui)
                });
                h_flex().flex_none().gap(rems(0.3)).children(caps).into_any_element()
            }
        })
    }

    /// Small drawings of all themes. The page shows the chosen one.
    pub(super) fn theme_tiles(&self, at: usize, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let themes = self.host.themes();
        let now = themes.get(&self.host.config().look.theme);
        let tiles = themes.all().iter().enumerate().map(|(index, theme)| {
            let id = theme.id.clone();
            let pick = act(move |page, cx| page.use_theme(&id, cx));
            theme_tile(theme, theme.id == now.id, false, ui)
                .id(("theme-tile", index))
                .on_click(does(at, &pick, cx))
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
