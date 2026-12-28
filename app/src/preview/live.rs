//! Websites in the preview: when they load, and what stands in their place
//! until there is something to see.

#[cfg(target_family = "wasm")]
pub use super::web::*;
#[cfg(not(target_family = "wasm"))]
pub use crate::platform::site::{open, reserve_keys, SiteEvent, Sites, State};

use super::{
    strip::{Phase, Slot},
    PreviewEvent, PreviewPane,
};
use crate::{
    components::{glyph, keycap, problem_card, spinner, Button, Kind},
    context::Spot,
    theme::MONO,
    ui::Ui,
};
use gpui::{
    canvas, div, prelude::*, rems, AnyElement, Context, Div, Entity, MouseButton, MouseDownEvent,
    Window,
};
use navgator_core::{command::Command, item::Site, plugin::Load};
use std::rc::Rc;

/// The sizes of websites assume this text size.
const USUAL: f32 = 14.;

impl PreviewPane {
    /// The website on the screen, once the user may see it.
    pub(super) fn page(&self) -> Option<&Site> {
        let slot = self.strip.active().filter(|_| self.offers.is_none())?;
        slot.site().filter(|site| slot.fresh && self.may_load(site))
    }

    fn may_load(&self, site: &Site) -> bool {
        site.trusted || self.agreed.borrow().contains(&site.url)
    }

    /// Load the page on the screen, and those that want to come to the front.
    pub(super) fn load_sites(&mut self, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        let active = self.strip.active().map(|slot| slot.key.clone());
        let mut wanted = self
            .strip
            .slots()
            .iter()
            .filter(|slot| {
                slot.fresh && (slot.of.tab.promote || Some(&slot.key) == active.as_ref())
            })
            .filter_map(|slot| Some((slot.key.clone(), slot.site()?.clone())))
            .filter(|(_, site)| self.may_load(site))
            .collect::<Vec<_>>();
        // The last one that loads is the last one to leave the pool.
        wanted.sort_by_key(|(key, _)| Some(key) == active.as_ref());
        let room = self.room.get();
        for (key, site) in wanted {
            self.sites
                .update(cx, |sites, cx| sites.load(&site.url, room, cx));
            // A page that is still warm sends no news.
            self.check_site(&key, &site.url, cx);
        }
    }

    fn check_site(&mut self, key: &str, url: &str, cx: &mut Context<Self>) {
        if self.sites.read(cx).state(url).is_some_and(State::is_good) {
            self.ready(key);
            self.layout();
        }
    }

    pub(super) fn on_site(&mut self, _: Entity<Sites>, event: &SiteEvent, cx: &mut Context<Self>) {
        match event {
            SiteEvent::Changed(url) => {
                let slots = self.strip.slots().iter();
                let keys = slots
                    .filter(|slot| slot.site().is_some_and(|site| site.url == *url))
                    .map(|slot| slot.key.clone())
                    .collect::<Vec<_>>();
                for key in keys {
                    self.check_site(&key, url, cx);
                }
            }
            SiteEvent::Outside(url) => cx.emit(PreviewEvent::Url(url.clone())),
            SiteEvent::Trouble(problem) => {
                cx.emit(PreviewEvent::Trouble(problem.clone(), self.item.clone()))
            }
        }
        cx.notify();
    }

    /// The plugin may look for the preview without a yes of the user.
    pub(super) fn may_ask(&self, slot: &Slot) -> bool {
        slot.of.tab.load != Load::OnConfirm || self.agreed.borrow().contains(&self.name_of(slot))
    }

    /// Such a tab can ask a server. Being the first one is no choice of the
    /// user, who may only walk past the item.
    pub(super) fn waits_for_look(&self, slot: &Slot) -> bool {
        slot.of.tab.load == Load::OnOpen
            && slot.phase == Phase::Waiting
            && !slot.opened
            && !self.focused
    }

    /// Names a tab of this item among the things that the user agreed to.
    fn name_of(&self, slot: &Slot) -> String {
        let id = self.item.as_ref().map(|item| item.id.to_string());
        format!("{} {}", slot.key, id.unwrap_or_default())
    }

    /// The site that waits for a yes, or only its address when the plugin has
    /// not said more.
    pub(super) fn asks(&self) -> Option<String> {
        let slot = self.strip.active().filter(|_| self.offers.is_none())?;
        match slot.site() {
            Some(site) if slot.fresh => (!self.may_load(site)).then(|| site.url.clone()),
            _ if slot.phase == Phase::Waiting && !self.may_ask(slot) => {
                let site = self.item.as_ref().and_then(|item| item.site.as_ref());
                // The address of another site would be a lie.
                let site = site.filter(|site| !site.trusted);
                Some(site.map(|site| site.url.clone()).unwrap_or_default())
            }
            _ => None,
        }
    }

    /// The user said yes to the site on the screen. `false` when nothing asked.
    pub(super) fn agree(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(url) = self.asks() else {
            return false;
        };
        self.agreed.borrow_mut().insert(url);
        if let Some(name) = self.strip.active().map(|slot| self.name_of(slot)) {
            self.agreed.borrow_mut().insert(name);
        }
        self.strip.stay();
        let key = self.strip.active().map(|slot| slot.key.clone());
        let waits = |slot: &Slot| !slot.fresh;
        match key {
            Some(key) if self.strip.active().is_some_and(waits) => self.load(&key, cx),
            _ => self.load_sites(cx),
        }
        cx.notify();
        true
    }

    pub(super) fn forget_sites(&mut self, cx: &mut Context<Self>) {
        self.agreed.borrow_mut().clear();
        let this = cx.weak_entity();
        let mut later = cx.to_async();
        self.sites.update(cx, |sites, cx| {
            let done = move || {
                // The window may be gone by now.
                let _ = this.update(&mut later, |this, cx| {
                    cx.emit(PreviewEvent::Say("Websites start fresh now".to_string()));
                    this.load_sites(cx);
                });
            };
            sites.forget(done, cx);
        });
    }

    /// A website instead of the pieces, when the tab has one.
    pub(super) fn site_view(
        &mut self,
        ui: &Ui,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if let Some(url) = self.asks() {
            return Some(self.asking(&url, ui, cx).into_any_element());
        }
        let slot = self.strip.active()?;
        if self.waits_for_look(slot) {
            return None;
        }
        let url = slot.site()?.url.clone();
        // It fades with the panel, but the page cannot.
        if !self.visible {
            return Some(div().size_full().into_any_element());
        }
        if self.page().is_none() {
            return Some(waiting(&url, ui, cx).into_any_element());
        }
        let (dark, zoom) = (ui.palette.dark, ui.rem / USUAL);
        let state = self.sites.update(cx, |sites, _| {
            sites.look(dark, zoom);
            sites.state(&url).cloned()
        });
        let body = match state {
            Some(State::Failed(problem)) => {
                let this = cx.weak_entity();
                let again = move |_: &mut Window, cx: &mut gpui::App| {
                    let _ = this.update(cx, |this, cx| this.reload(cx));
                };
                div()
                    .size_full()
                    .p(rems(ui.size.pane + 0.3))
                    .child(problem_card(
                        &problem,
                        self.item.as_ref(),
                        Some(Box::new(again)),
                        ui,
                    ))
                    .into_any_element()
            }
            _ if self.sites.read(cx).is_painted(&url) => {
                let view = self
                    .sites
                    .update(cx, |sites, cx| sites.view(&url, window, cx));
                match view {
                    Some(Ok(page)) => page,
                    Some(Err(problem)) => {
                        problem_card(&problem, self.item.as_ref(), None, ui).into_any_element()
                    }
                    None => waiting(&url, ui, cx).into_any_element(),
                }
            }
            _ => waiting(&url, ui, cx).into_any_element(),
        };
        let room = Rc::clone(&self.room);
        Some(
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.bar(&url, ui, cx))
                .child(
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(
                            canvas(move |bounds, _, _| room.set(bounds.size), |_, (), _, _| {})
                                .absolute()
                                .size_full(),
                        )
                        .child(body),
                )
                .into_any_element(),
        )
    }

    /// Where the page is, and the way back.
    fn bar(&self, url: &str, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let sites = self.sites.read(cx);
        let here = sites.address(url).unwrap_or_else(|| url.to_string());
        let (back, forward) = sites.steps(url);
        let loading = sites.state(url) == Some(&State::Loading);
        let step = |id: &'static str, name: &'static str, sign: &str, back: bool| {
            let url = url.to_string();
            Button::new(id, "", Kind::Tool)
                .title(name)
                .icon(crate::choice::sign(sign))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.sites.read(cx).step(&url, back);
                    cx.notify();
                }))
        };
        let palette = ui.palette;
        let shown = here
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_string();
        div()
            .flex_none()
            .h(rems(1.9))
            .px(rems(ui.size.pane * 0.6))
            .flex()
            .items_center()
            .gap(rems(0.2))
            .border_b_1()
            .border_color(palette.hairline)
            .when(back || forward, |bar| {
                bar.child(step("site-back", "Back", "\u{f060}", true))
                    .child(step("site-forward", "Forward", "\u{f061}", false))
            })
            .child(match loading {
                true => div()
                    .w(rems(ui.size.icon * 1.2 + 0.5))
                    .flex()
                    .justify_center()
                    .child(spinner("site-loading", cx))
                    .into_any_element(),
                false => Button::of(Command::ReloadPreview, Kind::Tool).into_any_element(),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(rems(0.3))
                    .truncate()
                    .font_family(MONO)
                    .text_size(rems(ui.size.small))
                    .text_color(palette.muted)
                    .child(shown),
            )
            .when(self.focused, |bar| {
                // Enter goes in, and the key for back comes out.
                let (key, label) = match self.inside {
                    true => (ui.key(&Command::Back.into()), "Leave the page"),
                    false => ("enter".parse().ok(), "Use the page"),
                };
                bar.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(rems(0.3))
                        .text_size(rems(ui.size.small))
                        .text_color(palette.muted)
                        .children(key.map(|key| keycap(&key, false, ui)))
                        .child(label),
                )
            })
            .on_mouse_down(MouseButton::Right, {
                let here = here.clone();
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(PreviewEvent::Menu(Spot::Site(here.clone()), event.position));
                })
            })
            .child(
                Button::new("site-open", "", Kind::Tool)
                    .title("Open in the browser")
                    .icon(crate::choice::sign("\u{f08e}"))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(PreviewEvent::Url(here.clone()));
                    })),
            )
    }

    /// Loading tells a site who asks, so a stranger waits for a yes.
    fn asking(&self, url: &str, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let open = url.to_string();
        let why = match url.is_empty() {
            true => "This preview shows a website. It asks nobody before you say so.",
            false => "This is not one of your sites. It learns your address when it loads.",
        };
        middle(ui)
            .child(glyph("\u{f0ac}", ui).text_size(rems(2.)).w(rems(3.)))
            .when(!url.is_empty(), |card| card.child(address(url, ui)))
            .child(
                div()
                    .max_w(rems(24.))
                    .text_center()
                    .text_color(ui.palette.muted)
                    .text_size(rems(ui.size.small + 0.06))
                    .child(why),
            )
            .child(
                div()
                    .pt(rems(0.4))
                    .flex()
                    .gap(rems(0.5))
                    .child(
                        Button::new("site-load", "Press Enter to load", Kind::Primary).on_click(
                            cx.listener(|this, _, _, cx| {
                                cx.emit(PreviewEvent::Focus);
                                this.agree(cx);
                            }),
                        ),
                    )
                    .when(!url.is_empty(), |row| {
                        row.child(
                            Button::new("site-out", "Open in the browser", Kind::Plain).on_click(
                                cx.listener(move |_, _, _, cx| {
                                    cx.emit(PreviewEvent::Url(open.clone()));
                                }),
                            ),
                        )
                    }),
            )
    }
}

fn middle(ui: &Ui) -> Div {
    div()
        .size_full()
        .p(rems(ui.size.pane))
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(rems(0.5))
}

fn address(url: &str, ui: &Ui) -> Div {
    div()
        .max_w_full()
        .truncate()
        .font_family(MONO)
        .font_weight(ui.palette.strong())
        .child(url.to_string())
}

fn waiting(url: &str, ui: &Ui, cx: &Context<PreviewPane>) -> Div {
    middle(ui)
        .child(spinner("site-waiting", cx))
        .child(address(url, ui).text_color(ui.palette.muted))
}
