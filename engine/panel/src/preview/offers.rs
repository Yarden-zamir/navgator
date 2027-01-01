//! The page behind the "+" tab: the previews that this item can have, in the
//! row and the order where they show, each with a switch, and the way to a new
//! one.

use super::{
    rows::{self, Moved, Rows, To},
    PreviewEvent, PreviewPane,
};
use crate::{
    components::{glyph, icon, keycap, row, Button},
    theme::Shapes,
    ui::Ui,
};
use gpui::{div, prelude::*, rems, AnyElement, Context, KeyDownEvent, SharedString};
use navgator_core::{
    command::{Bound, Command, Where},
    host::{layout::Level, TabOf},
    item::Icon,
    plugin::Load,
    problem::Problem,
    user::{self, new_preview},
};
use std::{cmp::Ordering, sync::Arc};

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
        let tab_of = &tab.tab;
        let when = match tab_of.load {
            _ if tab_of.maybe => ", when there is something to show",
            Load::OnConfirm => ", asks before it loads",
            _ => "",
        };
        Offer {
            icon: tab_of.icon.clone().or_else(|| Icon::glyph("\u{f06e}")),
            title: tab_of.title.clone().into(),
            about: format!("{from}{when}").into(),
            place,
            does: Does::Switch(tab.key()),
        }
    }

    fn offers(&self) -> Vec<Offer> {
        let Some(item) = &self.item else {
            return Vec::new();
        };
        let (now, _) = self.host.layout(item);
        let levels = self.host.levels(item).into_iter().map(|(level, name)| {
            let (sign, about) = match level.cmp(&now) {
                Ordering::Equal => ("\u{f192}", "What you change here holds for these"),
                Ordering::Less => ("\u{f10c}", "Give these rows of their own"),
                Ordering::Greater => ("\u{f10c}", "Go back to what holds for these"),
            };
            Offer {
                icon: Icon::glyph(sign),
                title: name.into(),
                about: about.into(),
                place: Place::Level,
                does: Does::Level(level.clone(), level == now),
            }
        });
        let rows = Rows::of(&self.host, item);
        let switches =
            [(rows.top, Place::Top), (rows.bottom, Place::Bottom), (rows.off, Place::Off)]
                .into_iter()
                .flat_map(|(tabs, place)| tabs.into_iter().map(move |tab| self.offer(&tab, place)));
        let new = [
            ("\u{f0ac}", "A website", "Its address can hold the name of the item", false),
            ("\u{f120}", "What a program prints", "It runs in the folder of the item", true),
        ];
        let new = new.map(|(sign, title, about, program)| Offer {
            icon: Icon::glyph(sign),
            title: title.into(),
            about: about.into(),
            place: Place::New,
            does: Does::New(program),
        });
        levels.chain(switches).chain(new).collect()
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
        let mut found = chords.iter().filter_map(|chord| keymap.find(Where::Settings, chord));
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
        let to = self.item.as_ref().and_then(|item| Rows::of(&self.host, item).step(key, down));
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
        let Some(item) = &self.item else { return };
        let said = format!("{} moved", self.title_of(key));
        // The page shows the order of the config, the tabs that of the screen.
        let seen = if ask { self.shown() } else { Vec::new() };
        let moved = rows::shift(&self.host, &said, item, key, to, &seen);
        self.moved(moved, ask, cx);
    }

    /// Leave a tab out, and let the user say for which items.
    pub fn hide_tab(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(item) = &self.item else { return };
        let said = format!("{} is off", self.title_of(key));
        self.moved(rows::switch(&self.host, &said, item, key, false), true, cx);
    }

    fn moved(&mut self, moved: Result<Moved, Problem>, ask: bool, cx: &mut Context<Self>) {
        self.rows_changed(cx);
        let moved = self.tried(moved, cx).filter(|moved| ask && moved.now != moved.before);
        if let Some(moved) = moved {
            cx.emit(PreviewEvent::Moved(moved));
        }
    }

    fn rows_changed(&mut self, cx: &mut Context<Self>) {
        self.refresh_tabs(cx);
        cx.emit(PreviewEvent::Rows);
    }

    /// What came of it, or the reason on the screen.
    fn tried<T>(&self, result: Result<T, Problem>, cx: &mut Context<Self>) -> Option<T> {
        result.map_err(|problem| cx.emit(PreviewEvent::Trouble(problem, None))).ok()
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
                let what = format!("{} is {}", offer.title, if on { "on" } else { "off" });
                self.tried(rows::switch(&self.host, &what, item, key, on), cx);
                self.stay_on(key);
                self.rows_changed(cx);
            }
            Does::Level(_, true) => {}
            Does::Level(level, _) => {
                let (now, rows) = self.host.layout(item);
                // A closer level starts with what shows now.
                let rows = (*level < now).then_some(&rows);
                let what = format!("Rows of previews for: {}", offer.title);
                self.tried(self.host.use_level(&what, item, level, rows), cx);
                self.rows_changed(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn offers_view(&self, ui: &Ui, cx: &Context<Self>) -> Option<AnyElement> {
        let at = self.offers?;
        let quiet = |text: &'static str| div().pad(ui.size.side, 0.2).quiet(ui).child(text);
        let offers = self.offers();
        let mut page = div()
            .id("offers")
            .size_full()
            .overflow_y_scroll()
            .p(rems(ui.size.pane))
            .flex()
            .flex_col();
        for (place, title, empty) in [
            (Place::Level, "These rows are for", ""),
            (Place::Top, "Upper row", "Nothing is left up here"),
            (Place::Bottom, "Lower row", "Move a preview down here, and you see two at once"),
            (Place::Off, "Off", ""),
            (Place::New, "Add your own", ""),
        ] {
            let here = offers.iter().enumerate().filter(|(_, offer)| offer.place == place);
            let here = here.map(|(index, offer)| self.offer_row(index, offer, index == at, ui, cx));
            let here = here.collect::<Vec<_>>();
            let none = here.is_empty();
            if none && empty.is_empty() {
                continue;
            }
            let heading = div()
                .px(rems(ui.size.side))
                .pt(rems(0.7))
                .pb(rems(0.25))
                .font_weight(ui.palette.strong());
            page = page
                .child(heading.child(title))
                .children(none.then(|| quiet(empty)))
                .children(here);
        }
        let key = |command: Command| {
            let key = ui.keymap.chord(command);
            key.map(|key| keycap(key, ui.lit(key), ui))
        };
        let hint = quiet("Move, also between the rows. Tabs can be dragged too.")
            .pt(rems(0.9))
            .across(0.35)
            .children(key(Command::MoveUp))
            .children(key(Command::MoveDown));
        Some(page.child(hint).into_any_element())
    }

    fn offer_row(
        &self,
        index: usize,
        offer: &Offer,
        selected: bool,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = ui.palette;
        let strong = selected && self.focused;
        let quiet = palette.quiet(strong);
        let (switch, color) = match offer.place {
            Place::Top | Place::Bottom => ("\u{f205}", palette.accent),
            Place::Off => ("\u{f204}", palette.muted),
            Place::New => ("\u{f067}", palette.muted),
            Place::Level => ("", palette.muted),
        };
        let step = |id: &'static str, command: Command, down: bool| {
            Button::tool(id, command.title(), command.icon())
                .on_click(cx.listener(move |this, _, _, cx| this.move_offer(index, down, cx)))
        };
        let moves = selected && matches!(offer.place, Place::Top | Place::Bottom);
        let steps = moves.then(|| {
            let up = step("offer-up", Command::MoveUp, false);
            div().flex_none().flex().child(up).child(step("offer-down", Command::MoveDown, true))
        });
        let sign = offer.icon.as_ref().map(|own| icon(own, &offer.title, ui).text_color(quiet));
        let about = div().rest().truncate().small(ui).text_color(quiet);
        row(("offer", index), selected, self.focused, ui)
            .rounded(palette.corner())
            .when(offer.place == Place::Off, |row| row.opacity(0.75))
            .children(sign)
            .child(div().flex_none().child(offer.title.clone()))
            .child(about.child(offer.about.clone()))
            .children(steps)
            .child(
                glyph(switch, ui)
                    .w(rems(ui.size.icon * 1.6))
                    .text_size(rems(ui.size.icon * 1.4))
                    .text_color(if strong { quiet } else { color }),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.take_offer(index, cx)))
    }
}
