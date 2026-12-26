//! The settings that people change often, and where the items come from. The
//! rest is in the config file.

use super::{
    draw::{segments, source_sign},
    Again, Overlay, Shell,
};
use crate::{
    choice::{self, Choice, Pick},
    components::{glyph, icon, spinner, Button, Dialog, Kind},
    theme::MONO,
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, Context, Div};
use navgator_core::{command::Command, host::Host, plugin::Effect};
use serde_json::Value;

fn title(text: &'static str, ui: &Ui) -> Div {
    div()
        .pt(rems(0.3))
        .font_weight(ui.palette.strong())
        .text_color(ui.palette.accent)
        .child(text)
}

fn line(name: &'static str, control: AnyElement) -> Div {
    div()
        .flex()
        .items_center()
        .gap(rems(0.8))
        .child(div().w(rems(13.)).flex_none().child(name))
        .child(control)
}

impl Shell {
    /// One of a few values of the config, side by side.
    fn choices(&self, id: usize, all: Vec<Choice>, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let on = all.iter().position(|choice| choice.row.on).unwrap_or(0);
        let values = all
            .iter()
            .enumerate()
            .map(|(index, choice)| (index.to_string(), choice.row.label.to_string()))
            .collect::<Vec<_>>();
        let this = cx.weak_entity();
        segments(id, &values, &on.to_string(), ui, move |by, window, cx| {
            let pick = all[(on as isize + by) as usize].pick.clone();
            let _ = this.update(cx, |this, cx| this.pick(pick, window, cx));
        })
    }

    fn switch(
        &self,
        id: usize,
        path: &'static str,
        now: bool,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let values = [("true", "On"), ("false", "Off")]
            .map(|(value, label)| (value.to_string(), label.to_string()));
        let this = cx.weak_entity();
        segments(id, &values, &now.to_string(), ui, move |_, window, cx| {
            let pick = Pick::Set(path, Value::Bool(!now));
            let _ = this.update(cx, |this, cx| this.pick(pick, window, cx));
        })
    }

    pub(super) fn modes(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        self.choices(100, choice::modes(self.config.look.mode), ui, cx)
    }

    pub(super) fn settings_card(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let config = &self.config;
        let quiet = ui.palette.muted;
        let theme = self
            .themes
            .iter()
            .find(|theme| theme.id == config.look.theme)
            .map_or("", |theme| theme.name.as_str())
            .to_string();
        let catalog = self.host.catalog();
        let sources = catalog.sources.iter().enumerate().map(|(index, source)| {
            let bad = source.problem.clone();
            let about = match &bad {
                Some(problem) => problem.title.clone(),
                None if source.items == 1 => "1 item".to_string(),
                None => format!("{} items", source.items),
            };
            let sign = source_sign(bad.is_some()).expect("it is a glyph");
            div()
                .flex()
                .items_center()
                .gap(rems(0.5))
                .child(if source.loading {
                    spinner(format!("source-{index}"), cx).into_any_element()
                } else {
                    icon(&sign, &source.source, ui)
                        .text_color(quiet)
                        .into_any_element()
                })
                .child(source.source.clone())
                .child(div().text_color(quiet).child(source.plugin.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(quiet)
                        .child(about),
                )
                .children(bad.map(|problem| {
                    Button::new(format!("why-{index}"), "Why", Kind::Plain).on_click(cx.listener(
                        move |this, _, window, cx| {
                            let overlay = Overlay::Problem(problem.clone(), Again::Look);
                            this.show_overlay(overlay, window, cx);
                        },
                    ))
                }))
        });
        let sources = sources.collect::<Vec<_>>();
        let hotkey = config
            .app
            .hotkey
            .parse::<navgator_core::command::Chord>()
            .map_or_else(|_| config.app.hotkey.clone(), |chord| chord.signs());
        let page = div()
            .id("settings")
            .overflow_y_scroll()
            .track_scroll(&self.overlay_scroll)
            .p(rems(0.9))
            .flex()
            .flex_col()
            .gap(rems(0.5))
            .child(title("Look", ui))
            .child(line(
                "Theme",
                Button::of(Command::Themes, Kind::Plain)
                    .label(theme)
                    .into_any_element(),
            ))
            .child(line("Light or dark", self.modes(ui, cx)))
            .child(line(
                "Row height",
                self.choices(101, choice::densities(config.look.density), ui, cx),
            ))
            .child(line(
                "Size",
                div()
                    .flex()
                    .items_center()
                    .gap(rems(0.4))
                    .child(Button::of(Command::Smaller, Kind::Plain).label(""))
                    .child(Button::of(Command::Bigger, Kind::Plain).label(""))
                    .child(
                        div()
                            .text_color(quiet)
                            .child(format!("{:.0} %", self.saved.zoom * 100.)),
                    )
                    .into_any_element(),
            ))
            .child(title("List", ui))
            .child(line(
                "Sort by",
                self.choices(102, choice::sorts(config.list.sort), ui, cx),
            ))
            .child(line(
                "Group by folder",
                self.switch(103, "list.group", config.list.group, ui, cx),
            ))
            .child(title("Window", ui))
            .child(line(
                "Hide when it loses the keyboard",
                self.switch(104, "app.hide_on_blur", config.app.hide_on_blur, ui, cx),
            ))
            .child(line(
                "Key from everywhere",
                div()
                    .font_family(MONO)
                    .text_color(quiet)
                    .child(hotkey)
                    .into_any_element(),
            ))
            .child(title("Sources", ui))
            .children(sources)
            .child(
                div()
                    .flex()
                    .child(Button::of(Command::Sources, Kind::Plain)),
            );
        Dialog::new("Settings", 48.)
            .child(page)
            .footer(glyph("\u{f0f6}", ui).text_color(quiet))
            .footer(
                div()
                    .flex_1()
                    .text_color(quiet)
                    .child("Everything else is in the config file"),
            )
            .footer(
                Button::new("open-config", "Open the file", Kind::Plain).on_click(cx.listener(
                    |this, _, window, cx| match config_file(&this.host) {
                        Some(effect) => this.perform(effect, window, cx),
                        None => this.say("There is no config file here", window, cx),
                    },
                )),
            )
            .into_any_element()
    }
}

/// Open the config in the editor of the user. The host knows no paths, so this
/// asks the platform.
fn config_file(_: &Host) -> Option<Effect> {
    crate::platform::config_file().map(|path| Effect::Launch {
        program: "/usr/bin/open".to_string(),
        args: vec!["-t".to_string(), path],
        folder: None,
    })
}
