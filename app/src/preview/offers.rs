//! The page behind the "+" tab: the previews that this item can have, in the
//! row and the order where they show, each with a switch, and the way to a new
//! one.

use super::{
    rows::{self, Rows, To},
    PreviewEvent, PreviewPane,
};
use crate::{
    choice::sign,
    components::{glyph, icon, keycap, row, Button, Kind},
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, Context, KeyDownEvent, SharedString};
use navgator_core::{
    command::{Bound, Command, Where},
    host::{layout::Level, TabOf},
    item::Icon,
    plugin::Load,
    user::{self, new_preview},
};
use std::sync::Arc;

struct Offer {
    icon: Option<Icon>,
    title: SharedString,
    about: SharedString,
    place: Place,
    does: Does,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    /// Which items the rest of the page is about.
    Level,
    Top,
    Bottom,
    Off,
    New,
}

enum Does {
    /// Let this level decide, and whether it does already.
    Level(Level, bool),
    Switch(String),
    /// Whether it shows what a program prints, or else a website.
    New(bool),
}

impl PreviewPane {
    fn offer(&self, tab: &TabOf, place: Place) -> Offer {
        let from = match tab.plugin.as_str() {
            user::ID => "Yours".to_string(),
            id => {
                let info = self.host.plugins().find(|info| info.id == id);
                info.map(|info| info.name.clone()).unwrap_or_default()
            }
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
            place,
            does: Does::Switch(tab.key()),
        }
    }

    fn offers(&self) -> Vec<Offer> {
        let Some(item) = &self.item else {
            return Vec::new();
        };
        let rows = Rows::of(&self.host, item);
        let (now, _) = self.host.layout(item);
        let levels = self.host.levels(item).into_iter().map(|(level, name)| {
            let about = match (level == now, level < now) {
                (true, _) => "What you change here holds for these",
                (_, true) => "Give these rows of their own",
                _ => "Go back to what holds for these",
            };
            Offer {
                icon: sign(if level == now { "\u{f192}" } else { "\u{f10c}" }),
                title: name.into(),
                about: about.into(),
                place: Place::Level,
                does: Does::Level(level.clone(), level == now),
            }
        });
        let mut offers = levels.collect::<Vec<_>>();
        for (tabs, place) in [
            (&rows.top, Place::Top),
            (&rows.bottom, Place::Bottom),
            (&rows.off, Place::Off),
        ] {
            offers.extend(tabs.iter().map(|tab| self.offer(tab, place)));
        }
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
        offers.extend(new.map(|(glyph, title, about, program)| Offer {
            icon: sign(glyph),
            title: title.into(),
            about: about.into(),
            place: Place::New,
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

    /// The keys that move an entry of the settings move a preview too.
    pub(super) fn offers_move(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let Some(at) = self.offers else { return false };
        let keymap = Arc::clone(&Ui::get(cx).keymap);
        let chords = crate::keys::chords(&event.keystroke);
        let mut found = chords
            .iter()
            .filter_map(|chord| keymap.find(Where::Settings, chord));
        match found.next() {
            Some(Bound::Command(Command::MoveUp)) => self.move_offer(at, false, cx),
            Some(Bound::Command(Command::MoveDown)) => self.move_offer(at, true, cx),
            _ => return false,
        }
        true
    }

    fn move_offer(&mut self, at: usize, down: bool, cx: &mut Context<Self>) {
        self.offers = Some(at);
        let offers = self.offers();
        let Some(Does::Switch(key)) = offers.get(at).map(|offer| &offer.does) else {
            return;
        };
        let to = self
            .item
            .as_ref()
            .and_then(|item| Rows::of(&self.host, item).step(key, down));
        if let Some(to) = to {
            // The page itself says for which items.
            self.shift_tab(key, &to, false, cx);
            self.stay_on(key);
        }
    }

    /// The selection goes with the preview.
    fn stay_on(&mut self, key: &str) {
        let is = |offer: &Offer| matches!(&offer.does, Does::Switch(have) if have == key);
        if self.offers.is_some() {
            self.offers = self.offers().iter().position(is).or(self.offers);
        }
    }

    /// Put a tab in another place. `ask` lets the user say for which items.
    pub fn shift_tab(&mut self, key: &str, to: &To, ask: bool, cx: &mut Context<Self>) {
        let Some(item) = self.item.clone() else {
            return;
        };
        let said = format!("{} moved", self.title_of(key));
        // The page shows the order of the config, the tabs that of the screen.
        let seen = if ask { self.shown() } else { Vec::new() };
        let moved = rows::shift(&self.host, &item, key, to, &seen);
        self.rows_changed(cx);
        match moved {
            Ok(moved) if ask && moved.now != moved.before => {
                cx.emit(PreviewEvent::Moved(moved, said));
            }
            Ok(_) => {}
            Err(problem) => cx.emit(PreviewEvent::Trouble(problem, None)),
        }
    }

    fn rows_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_tabs(cx);
        cx.emit(PreviewEvent::Rows);
    }

    /// Leave a tab out, and let the user say for which items.
    pub fn hide_tab(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(item) = self.item.clone() else {
            return;
        };
        let said = format!("{} is off", self.title_of(key));
        let moved = rows::switch(&self.host, &item, key, false);
        self.rows_changed(cx);
        match moved {
            Ok(moved) => cx.emit(PreviewEvent::Moved(moved, said)),
            Err(problem) => cx.emit(PreviewEvent::Trouble(problem, None)),
        }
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
                let on = offer.place == Place::Off;
                if let Err(problem) = rows::switch(&self.host, item, key, on) {
                    cx.emit(PreviewEvent::Trouble(problem, None));
                }
                self.stay_on(key);
                self.rows_changed(cx);
            }
            Does::Level(_, true) => {}
            Does::Level(level, _) => {
                let (now, rows) = self.host.layout(item);
                // A closer level starts with what shows now.
                let rows = (*level < now).then_some(rows);
                if let Err(problem) = self.host.use_level(item, level, rows) {
                    cx.emit(PreviewEvent::Trouble(problem, None));
                }
                self.rows_changed(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn offers_view(&self, ui: &Ui, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.offers?;
        let palette = ui.palette;
        let heading = |text: &str| {
            div()
                .px(rems(ui.size.side))
                .pt(rems(0.7))
                .pb(rems(0.25))
                .font_weight(palette.strong())
                .child(text.to_string())
        };
        let quiet = |text: &'static str| {
            div()
                .px(rems(ui.size.side))
                .py(rems(0.2))
                .text_size(rems(ui.size.small))
                .text_color(palette.muted)
                .child(text)
        };
        let offers = self.offers();
        let mut page = div()
            .id("offers")
            .size_full()
            .overflow_y_scroll()
            .p(rems(ui.size.pane))
            .flex()
            .flex_col();
        for (place, title, empty) in [
            (Place::Level, "These rows are for", None),
            (Place::Top, "Upper row", Some("Nothing is left up here")),
            (
                Place::Bottom,
                "Lower row",
                Some("Move a preview down here, and you see two at once"),
            ),
            (Place::Off, "Off", None),
            (Place::New, "Add your own", None),
        ] {
            let here = offers
                .iter()
                .enumerate()
                .filter(|(_, offer)| offer.place == place)
                .map(|(index, offer)| self.offer_row(index, offer, index == at, ui, cx))
                .collect::<Vec<_>>();
            if here.is_empty() && empty.is_none() {
                continue;
            }
            let none = here.is_empty().then_some(empty).flatten();
            page = page
                .child(heading(title))
                .children(none.map(quiet))
                .children(here);
        }
        let key = |command: Command| {
            let key = ui.keymap.chord(command);
            key.map(|key| keycap(key, ui.lit(key), ui))
        };
        page = page.child(
            quiet("Move, also between the rows. Tabs can be dragged too.")
                .pt(rems(0.9))
                .flex()
                .items_center()
                .gap(rems(0.35))
                .children(key(Command::MoveUp))
                .children(key(Command::MoveDown)),
        );
        Some(page.into_any_element())
    }

    fn offer_row(
        &self,
        index: usize,
        offer: &Offer,
        selected: bool,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let strong = selected && self.focused;
        let quiet = match strong {
            true => palette.select_ink.opacity(0.85),
            false => palette.muted,
        };
        let (switch, color) = match offer.place {
            Place::Top | Place::Bottom => ("\u{f205}", palette.accent),
            Place::Off => ("\u{f204}", palette.muted),
            Place::New => ("\u{f067}", palette.muted),
            Place::Level => ("", palette.muted),
        };
        let moves = selected && matches!(offer.place, Place::Top | Place::Bottom);
        let step = |id: &'static str, command: Command, down: bool| {
            Button::new(id, "", Kind::Tool)
                .title(command.title())
                .icon(sign(command.icon()))
                .on_click(cx.listener(move |this, _, _, cx| this.move_offer(index, down, cx)))
        };
        let steps = moves.then(|| {
            div()
                .flex_none()
                .flex()
                .child(step("offer-up", Command::MoveUp, false))
                .child(step("offer-down", Command::MoveDown, true))
        });
        row(("offer", index), selected, self.focused, ui)
            .rounded(palette.corner())
            .when(offer.place == Place::Off, |row| row.opacity(0.75))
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
            .children(steps)
            .child(
                glyph(switch, ui)
                    .w(rems(ui.size.icon * 1.6))
                    .text_size(rems(ui.size.icon * 1.4))
                    .text_color(if strong { quiet } else { color }),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.take_offer(index, cx)))
            .into_any_element()
    }
}
