//! Websites in a browser page. Those that the page has itself are live, in a
//! frame above the canvas. Any other gets a card that opens it.

use crate::{
    components::{glyph, Button, Kind},
    platform::frames,
    theme::MONO,
    ui::Ui,
};
use gpui::{
    canvas, div, prelude::*, rems, AnyElement, App, Context, EventEmitter, FocusHandle, Keystroke,
    Pixels, Size, Window,
};
use navgator_core::{command::Keymap, problem::Problem};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Loading,
    Ready,
    /// Only a card; no reason to leave the tab that the user sees.
    Card,
    #[allow(dead_code, reason = "the pane draws it for the Mac")]
    Failed(Problem),
}

impl State {
    pub fn is_good(&self) -> bool {
        *self == Self::Ready
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SiteEvent {
    Changed(String),
    Outside(String),
    #[allow(dead_code, reason = "the pane hears it on the Mac")]
    Trouble(Problem),
}

#[derive(Default)]
pub struct Sites {
    urls: BTreeMap<String, State>,
    /// What is on the screen.
    shown: Option<String>,
}

impl EventEmitter<SiteEvent> for Sites {}

pub fn open(_: &mut Context<Sites>) -> Sites {
    Sites::default()
}

pub fn reserve_keys(_: &Keymap, _: &mut App) {}

impl Sites {
    pub fn load(&mut self, url: &str, _: Size<Pixels>, cx: &mut Context<Self>) {
        let url = url.to_string();
        if !frames::has(&url) {
            self.urls.insert(url, State::Card);
            return;
        }
        self.urls.entry(url.clone()).or_insert(State::Loading);
        let (send, loaded) = tokio::sync::oneshot::channel();
        frames::load(&url, move || {
            // The app may be gone when a slow page arrives.
            let _ = send.send(());
        });
        cx.spawn(async move |this, cx| {
            if loaded.await.is_ok() {
                let _ = this.update(cx, |this, cx| {
                    let old = this.urls.insert(url.clone(), State::Ready);
                    if old != Some(State::Ready) {
                        cx.emit(SiteEvent::Changed(url));
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }

    pub fn state(&self, url: &str) -> Option<&State> {
        self.urls.get(url)
    }

    pub fn is_painted(&self, url: &str) -> bool {
        self.state(url)
            .is_some_and(|state| *state != State::Loading)
    }

    pub fn view(
        &mut self,
        url: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Result<AnyElement, Problem>> {
        if self.state(url) == Some(&State::Ready) {
            let url = url.to_string();
            if self.shown.as_ref() != Some(&url) {
                self.hide();
                self.shown = Some(url.clone());
            }
            let place = canvas(
                |_, _, _| {},
                move |bounds, (), _, _| frames::place(&url, bounds),
            );
            return Some(Ok(place.size_full().into_any_element()));
        }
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

    pub fn reload(&mut self, url: &str, _: &mut Context<Self>) {
        frames::reload(url);
    }

    pub fn step(&self, _: &str, _: bool) {}

    pub fn steps(&self, _: &str) -> (bool, bool) {
        (false, false)
    }

    pub fn address(&self, _: &str) -> Option<String> {
        None
    }

    /// The other row can still show one of its own.
    pub fn hide(&mut self) {
        if let Some(url) = self.shown.take() {
            frames::hide(&url);
        }
    }

    pub fn scroll(&self, url: &str, lines: f32) {
        frames::scroll(url, lines);
    }

    pub fn look(&mut self, dark: bool, _: f32) {
        frames::look(dark);
    }

    pub fn forget(&mut self, done: impl FnOnce() + 'static, _: &mut Context<Self>) {
        frames::forget();
        self.urls.clear();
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
