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
    div, prelude::*, px, rems, AnyElement, Context, CursorStyle, Div, SharedString, Window,
};
use navgator_core::command::Command;

impl Page {
    pub(super) fn control(
        &self,
        at: usize,
        row: &Row,
        recording: Option<&Recording>,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = ui.palette;
        let this = cx.weak_entity();
        Some(match &row.control {
            Control::None | Control::Themes => return None,
            Control::Choice { all, on } => {
                let (all, on) = (all.clone(), *on);
                let values = all.iter().enumerate();
                let values = values
                    .map(|(index, (label, _))| (index.to_string(), label.to_string()))
                    .collect::<Vec<_>>();
                let turn = move |by: isize, window: &mut Window, cx: &mut gpui::App| {
                    let act = all[(on as isize + by) as usize].1.clone();
                    let _ = this.update(cx, |this, cx| this.press(at, &act, window, cx));
                };
                div()
                    .flex_none()
                    .child(segments(300 + at, &values, &on.to_string(), ui, turn))
                    .into_any_element()
            }
            Control::Switch { on, turn } => {
                let turn = turn.clone();
                switch(*on, ui)
                    .id(("switch", at))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.press(at, &turn, window, cx);
                    }))
                    .into_any_element()
            }
            Control::Step { text, less, more } => {
                let button = |id: &'static str, sign: &'static str, act: &Act| {
                    let act = act.clone();
                    Button::new(format!("{id}-{at}"), sign, Kind::Plain).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.press(at, &act, window, cx);
                        },
                    ))
                };
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.3))
                    .child(button("less", "−", less))
                    .child(
                        div()
                            .w(rems(2.2))
                            .flex()
                            .justify_center()
                            .child(text.clone()),
                    )
                    .child(button("more", "+", more))
                    .into_any_element()
            }
            Control::Button(label) => {
                let act = row.enter.clone();
                Button::new(format!("button-{at}"), label.clone(), Kind::Plain)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(act) = &act {
                            this.press(at, act, window, cx);
                        }
                    }))
                    .into_any_element()
            }
            Control::Keys(keys) => {
                let waits = recording.filter(|one| !matches!(one, Recording::Taken { .. }));
                if waits.is_some() {
                    return Some(recorder::waiting(ui).into_any_element());
                }
                let caps = keys.iter().enumerate().map(|(index, key)| {
                    let remove = key.remove.clone().filter(|_| at == self.at);
                    div()
                        .flex()
                        .items_center()
                        .child(keycap(&key.chord, false, ui))
                        .children(remove.map(|act| {
                            div()
                                .id(SharedString::from(format!("unbind-{at}-{index}")))
                                .px(rems(0.2))
                                .text_color(palette.muted)
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |style| style.text_color(palette.error_ink))
                                .child("×")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.press(at, &act, window, cx);
                                }))
                        }))
                });
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.3))
                    .children(caps.collect::<Vec<_>>())
                    .into_any_element()
            }
        })
    }

    /// Small drawings of all themes. The page shows the chosen one.
    pub(super) fn theme_tiles(&self, at: usize, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let palette = ui.palette;
        let now = self.theme_at();
        let tiles = self.themes.all.iter().enumerate().map(|(index, theme)| {
            let on = index == now;
            div()
                .id(("theme-tile", index))
                .w(rems(8.3))
                .p(rems(0.14))
                .flex()
                .flex_col()
                .gap(rems(0.25))
                .border_2()
                .border_color(if on {
                    palette.accent
                } else {
                    gpui::transparent_black()
                })
                .rounded(palette.card_corner())
                .cursor(CursorStyle::PointingHand)
                .child(sample(&Palette::new(theme, palette.dark), ui))
                .child(
                    div()
                        .truncate()
                        .text_size(rems(ui.size.small + 0.04))
                        .when(on, |name| name.font_weight(palette.strong()))
                        .child(theme.name.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.at = at;
                    this.use_theme(index, cx);
                    this.focus(window, cx);
                }))
        });
        div()
            .pt(rems(0.3))
            .flex()
            .flex_wrap()
            .gap(rems(0.25))
            .children(tiles)
    }

    /// The key that the user pressed belongs to something else.
    pub(super) fn taken(
        &self,
        recording: Option<&Recording>,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let Some(Recording::Taken { taken, .. }) = recording else {
            return None;
        };
        let (take, leave) = (cx.weak_entity(), cx.weak_entity());
        Some(recorder::question(
            taken,
            Command::MenuPick,
            Box::new(move |_, window, cx| {
                let _ = take.update(cx, |this, cx| this.take_key(window, cx));
            }),
            Box::new(move |_, window, cx| {
                let _ = leave.update(cx, |this, cx| {
                    this.recording = None;
                    this.focus(window, cx);
                    cx.notify();
                });
            }),
            ui,
        ))
    }
}

/// On or off, readable without colors: the knob moves and the track fills.
pub fn switch(on: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    let round = |size: f32| {
        if palette.mono {
            px(0.)
        } else {
            px(size * ui.rem)
        }
    };
    div()
        .flex_none()
        .w(rems(2.1))
        .h(rems(1.15))
        .p(rems(0.13))
        .flex()
        .items_center()
        .when(on, |track| track.justify_end())
        .rounded(round(0.6))
        .border(palette.edge())
        .border_color(if on && !palette.cards {
            palette.accent
        } else {
            palette.line
        })
        .bg(if on { palette.accent } else { palette.surface })
        .cursor(CursorStyle::PointingHand)
        .child(div().size(rems(0.68)).rounded(round(0.4)).bg(if on {
            palette.accent_ink
        } else {
            palette.muted
        }))
}
