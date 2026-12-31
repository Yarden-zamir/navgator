//! What the product is for: the first question it asks, and a way to change that.

use super::{Overlay, Shell};
use crate::{
    components::{glyph, icon, row, Button, Dialog, Kind},
    theme::Shapes,
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, Context, Window};
use navgator_core::{
    command::{Chord, Command},
    config::{Doing, Shortcut},
    item::Item,
    plugin::Action,
    presets::Preset,
};
use serde_json::json;

pub struct Presets {
    pub all: Vec<Preset>,
    pub at: usize,
}

impl Shell {
    pub(super) fn show_presets(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let all = match self.host.presets() {
            Ok(all) => all,
            Err(problem) => return self.trouble(problem, cx),
        };
        let infos = self.host.plugins().collect::<Vec<_>>();
        let used = all.iter().position(|preset| preset.is_used(&self.config, &infos));
        self.show_overlay(Overlay::Presets(Presets { all, at: used.unwrap_or(0) }), window, cx);
    }

    pub(super) fn use_preset(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Presets(presets)) = &self.overlay else { return };
        let Some(preset) = presets.all.get(at).cloned() else { return };
        let infos = self.host.plugins().collect::<Vec<_>>();
        let what = format!("Preset: {}", preset.name);
        let product = self.host.world().product();
        let result = self.edits.rewrite(&what, |text| preset.apply(text, &infos, product));
        if self.check(result, cx) {
            self.close(window, cx);
            self.say(format!("{} · change it any time with >preset", preset.name), cx);
        }
    }

    /// The next key runs this action, from every app.
    pub(super) fn record_shortcut(
        &mut self,
        action: &Action,
        item: Option<&Item>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let run = format!("{}:{}", action.plugin, action.id);
        self.records = Some(Doing { run, on: item.map(|item| item.id.to_string()) });
        let name = item.map(|item| format!("{} \u{b7} {}", action.label, item.name));
        let name = name.unwrap_or_else(|| action.label.clone());
        self.show_overlay(Overlay::Record(name), window, cx);
    }

    pub(super) fn recorded(
        &mut self,
        chords: &[Chord],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chord) = chords.first() else { return };
        if chord.to_string() == "escape" {
            self.records = None;
            return self.close(window, cx);
        }
        let function = chord.key.len() > 1 && chord.key.starts_with('f');
        if !(chord.mods.cmd || chord.mods.ctrl || chord.mods.alt || function) {
            return self.say("It needs Command, Control or Option", cx);
        }
        let Some(doing) = self.records.take() else { return };
        self.close(window, cx);
        let key = chord.to_string();
        if self.config.shortcuts.contains_key(&key) || self.config.app.hotkey == key {
            return self.say(format!("{} is taken already", chord.signs()), cx);
        }
        let what = format!("{} in every app", chord.signs());
        let result = self.edits.adjust(&what, "shortcuts", |config| {
            let mut all = config.shortcuts.clone();
            all.insert(key.clone(), Shortcut::Run(doing.clone()));
            Ok(json!(all))
        });
        if self.check(result, cx) {
            self.say(format!("{} does it now, in every app", chord.signs()), cx);
        }
    }

    pub(super) fn presets_card(
        &self,
        presets: &Presets,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let names = presets.all.iter().enumerate().map(|(at, preset)| {
            row(("preset", at), at == presets.at, true, ui)
                .rounded(palette.corner())
                .child(glyph(preset.sign.clone(), ui))
                .child(div().min_w_0().truncate().child(preset.name.clone()))
                .on_click(cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    cx.stop_propagation();
                    if let Some(Overlay::Presets(presets)) = &mut this.overlay {
                        presets.at = at;
                    }
                    if event.click_count() == 2 {
                        this.use_preset(at, window, cx);
                    }
                    cx.notify();
                }))
        });
        let names = div().flex_none().w(rems(14.)).down(0.1).children(names);
        let about = presets.all.get(presets.at).map(|preset| self.about_preset(preset, ui));
        let body = div().flex().gap(rems(1.2)).p(rems(0.9)).child(names).children(about);
        let at = presets.at;
        let first = self.host.config().off.is_empty();
        let note = "Nothing of yours is lost, whatever you choose";
        let title = format!("What do you want {} for?", self.host.world().product().id);
        Dialog::new(title, 54.)
            .note(note)
            .child(body)
            .footer(div().flex_1())
            .footer(super::cards::leave(if first { "Decide later" } else { "Keep it as it is" }))
            .footer(
                Button::of(Command::MenuPick, Kind::Primary).label("Use it").icon(None).on_click(
                    cx.listener(move |this, _, window, cx| this.use_preset(at, window, cx)),
                ),
            )
            .into_any_element()
    }

    fn about_preset(&self, preset: &Preset, ui: &Ui) -> gpui::Div {
        let palette = ui.palette;
        let part = |title: &'static str| div().quiet(ui).small(ui).child(title);
        let infos = self.host.plugins().filter(|info| preset.plugins.contains(&info.id));
        let plugins = infos.map(|info| {
            let picture = info.icon.as_ref().map(|own| icon(own, &info.name, ui));
            div()
                .across(0.3)
                .px(rems(0.45))
                .py(rems(0.1))
                .rounded(palette.corner())
                .bg(palette.raised)
                .small(ui)
                .children(picture)
                .child(info.name)
        });
        let plugins = plugins.collect::<Vec<_>>();
        let keys = preset.shortcuts.iter().map(|(key, does)| {
            let does = match does {
                Shortcut::Search(text) => {
                    let mut infos = self.host.plugins();
                    let known = infos.find(|info| text.strip_prefix("in:") == Some(&info.id));
                    known.map_or_else(|| text.clone(), |info| info.name)
                }
                Shortcut::Run(doing) => doing.run.clone(),
                Shortcut::Press(keys) => format!("presses {}", keys.press),
            };
            let signs = key.parse::<navgator_core::command::Chord>().map(|chord| chord.signs());
            div()
                .across(0.5)
                .child(div().code().w(rems(4.)).child(signs.unwrap_or_else(|_| key.clone())))
                .child(div().text_color(palette.muted).child(does))
        });
        let keys = keys.collect::<Vec<_>>();
        div()
            .rest()
            .min_h(rems(17.))
            .down(0.7)
            .child(preset.about.clone())
            .when(!plugins.is_empty(), |all| {
                let plugins = div().flex().flex_wrap().gap(rems(0.3)).children(plugins);
                all.child(div().down(0.35).child(part("Turns on")).child(plugins))
            })
            .when(!keys.is_empty(), |all| {
                all.child(div().down(0.2).child(part("Keys that work in every app")).children(keys))
            })
            .when(!preset.asks.is_empty(), |all| {
                let asks = div().small(ui).child(preset.asks.clone());
                all.child(div().down(0.2).child(part("macOS will ask you to allow")).child(asks))
            })
    }
}
