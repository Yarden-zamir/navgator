//! The page behind the "+" tab: the previews that this item can have, each with
//! a switch, and the way to a new one.

use super::{PreviewEvent, PreviewPane};
use crate::{
    components::{glyph, icon, row},
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, Context, SharedString};
use navgator_core::{
    host::TabOf,
    item::Icon,
    plugin::Load,
    user::{self, new_preview},
};
use serde_json::json;
use std::sync::Arc;

struct Offer {
    icon: Option<Icon>,
    title: SharedString,
    about: SharedString,
    /// `None` for a new one.
    on: Option<bool>,
    does: Does,
}

enum Does {
    Switch(String),
    /// Whether it shows what a program prints, or else a website.
    New(bool),
}

impl PreviewPane {
    fn offers(&self) -> Vec<Offer> {
        let Some(item) = &self.item else {
            return Vec::new();
        };
        let config = self.host.config();
        let plugin = |tab: &TabOf| {
            let info = self.host.plugins().find(|info| info.id == tab.plugin);
            info.map(|info| info.name.clone()).unwrap_or_default()
        };
        let mut offers = self
            .host
            .all_tabs(item)
            .into_iter()
            .map(|tab| {
                let from = match tab.plugin.as_str() {
                    user::ID => "Yours".to_string(),
                    _ => plugin(&tab),
                };
                let when = match tab.tab.load {
                    _ if tab.tab.maybe => ", when there is something to show",
                    Load::OnConfirm => ", asks before it loads",
                    _ => "",
                };
                Offer {
                    icon: tab.tab.icon.clone(),
                    title: tab.tab.title.clone().into(),
                    about: format!("{from}{when}").into(),
                    on: Some(!config.preview.off.contains(&tab.key())),
                    does: Does::Switch(tab.key()),
                }
            })
            .collect::<Vec<_>>();
        let new = [
            (
                "\u{f0ac}",
                "A website",
                "Its address can hold the name of the item",
                false,
            ),
            (
                "\u{f120}",
                "What a program prints",
                "It runs in the folder of the item",
                true,
            ),
        ];
        offers.extend(new.map(|(sign, title, about, program)| Offer {
            icon: crate::choice::sign(sign),
            title: title.into(),
            about: about.into(),
            on: None,
            does: Does::New(program),
        }));
        offers
    }

    /// `false` when the page is not on the screen or the key is not for it.
    pub(super) fn offers_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.offers else { return false };
        let count = self.offers().len();
        match key {
            _ if count == 0 => return false,
            "up" => self.offers = Some((at + count - 1) % count),
            "down" => self.offers = Some((at + 1) % count),
            "enter" | "space" => self.take_offer(at, cx),
            _ => return false,
        }
        true
    }

    fn take_offer(&mut self, at: usize, cx: &mut Context<Self>) {
        self.offers = Some(at);
        let offers = self.offers();
        let (Some(offer), Some(item)) = (offers.get(at), &self.item) else {
            return;
        };
        match &offer.does {
            Does::New(program) => {
                let action = Box::new(new_preview(item, *program));
                cx.emit(PreviewEvent::Run(action, Arc::clone(item)));
            }
            Does::Switch(key) => {
                let mut off = self.host.config().preview.off.clone();
                match offer.on {
                    Some(true) => off.push(key.clone()),
                    _ => off.retain(|have| have != key),
                }
                if let Err(problem) = self.host.set_config("preview.off", &json!(off)) {
                    cx.emit(PreviewEvent::Trouble(problem, None));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn offers_view(&self, ui: &Ui, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.offers?;
        let palette = ui.palette;
        let heading = |text: String| {
            div()
                .px(rems(ui.size.side))
                .pt(rems(0.7))
                .pb(rems(0.25))
                .font_weight(palette.strong())
                .child(text)
        };
        let name = self.item.as_ref().map(|item| item.name.clone());
        let mut page = div()
            .id("offers")
            .size_full()
            .overflow_y_scroll()
            .p(rems(ui.size.pane))
            .flex()
            .flex_col();
        let mut new = false;
        for (index, offer) in self.offers().into_iter().enumerate() {
            if index == 0 && offer.on.is_some() {
                let name = name.clone().unwrap_or_default();
                page = page.child(heading(format!("Previews of {name}")));
            }
            if offer.on.is_none() && !new {
                new = true;
                page = page.child(heading("Add your own".to_string()));
            }
            let selected = index == at;
            let quiet = match selected && self.focused {
                true => palette.select_ink.opacity(0.85),
                false => palette.muted,
            };
            let (sign, color) = match offer.on {
                Some(true) => ("\u{f205}", palette.accent),
                Some(false) => ("\u{f204}", palette.muted),
                None => ("\u{f067}", palette.muted),
            };
            let color = if selected && self.focused {
                quiet
            } else {
                color
            };
            page = page.child(
                row(("offer", index), selected, self.focused, ui)
                    .rounded(palette.corner())
                    .when(offer.on == Some(false), |row| row.opacity(0.75))
                    .child(match &offer.icon {
                        Some(own) => icon(own, &offer.title, ui).text_color(quiet),
                        None => glyph("\u{f06e}", ui).text_color(quiet),
                    })
                    .child(div().flex_none().child(offer.title.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(ui.size.small))
                            .text_color(quiet)
                            .child(offer.about.clone()),
                    )
                    .child(
                        glyph(sign, ui)
                            .w(rems(ui.size.icon * 1.6))
                            .text_size(rems(ui.size.icon * 1.4))
                            .text_color(color),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.take_offer(index, cx))),
            );
        }
        Some(page.into_any_element())
    }
}
