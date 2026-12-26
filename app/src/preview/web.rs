//! A browser page cannot show another website inside the canvas of the app. A
//! card names the site and opens it in a new tab.

use crate::{
    components::{glyph, Button, Kind},
    theme::MONO,
    ui::Ui,
};
use gpui::{
    div, prelude::*, rems, AnyElement, App, Context, EventEmitter, FocusHandle, Keystroke, Pixels,
    Size, Window,
};
use navgator_core::{command::Keymap, problem::Problem};
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Loading,
    Ready,
    Failed(Problem),
}

impl State {
    /// A card is no reason to leave the tab that the user sees.
    pub fn is_good(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SiteEvent {
    Changed(String),
    Outside(String),
    Trouble(Problem),
}

#[derive(Default)]
pub struct Sites {
    urls: BTreeSet<String>,
}

impl EventEmitter<SiteEvent> for Sites {}

pub fn open(_: &mut Context<Sites>) -> Sites {
    Sites::default()
}

pub fn reserve_keys(_: &Keymap, _: &mut App) {}

impl Sites {
    pub fn load(&mut self, url: &str, _: Size<Pixels>, _: &mut Context<Self>) {
        self.urls.insert(url.to_string());
    }

    pub fn state(&self, url: &str) -> Option<&State> {
        self.urls.contains(url).then_some(&State::Ready)
    }

    pub fn is_painted(&self, url: &str) -> bool {
        self.urls.contains(url)
    }

    pub fn view(
        &mut self,
        url: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Result<AnyElement, Problem>> {
        let ui = Ui::get(cx);
        let card = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(rems(0.5))
            .child(glyph("\u{f0ac}", ui).text_size(rems(2.)).w(rems(3.)))
            .child(div().font_family(MONO).child(url.to_string()))
            .child(
                div()
                    .text_color(ui.palette.muted)
                    .child("In the app for the Mac, the website is live in here."),
            )
            .child({
                let url = url.to_string();
                Button::new("site-out", "Open", Kind::Primary).on_click(cx.listener(
                    move |_, _, _, cx| {
                        cx.emit(SiteEvent::Outside(url.clone()));
                    },
                ))
            });
        Some(Ok(card.into_any_element()))
    }

    pub fn reload(&mut self, _: &str, _: &mut Context<Self>) {}

    pub fn step(&self, _: &str, _: bool) {}

    pub fn steps(&self, _: &str) -> (bool, bool) {
        (false, false)
    }

    pub fn address(&self, _: &str) -> Option<String> {
        None
    }

    pub fn hide(&mut self) {}

    pub fn look(&mut self, _: bool, _: f32) {}

    pub fn forget(&mut self, done: impl FnOnce() + 'static, _: &mut Context<Self>) {
        done();
    }

    pub fn focus_handle(&self, _: &App) -> Option<FocusHandle> {
        None
    }

    pub fn is_focused(&self, _: &Window, _: &App) -> bool {
        false
    }

    pub fn press(&self, _: &Keystroke, _: &Window, _: &App) -> bool {
        false
    }
}
