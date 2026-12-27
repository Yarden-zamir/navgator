//! A strip of tabs with their state.

use super::{icon, keycap, spinner, tip, Button, Kind};
use crate::ui::{Does, Ui};
use gpui::{
    div, prelude::*, px, rems, App, Context, CursorStyle, FontWeight, IntoElement, MouseButton,
    Pixels, Point, ScrollHandle, SharedString, Window,
};
use navgator_core::{command::Command, item::Icon};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TabState {
    #[default]
    Ready,
    Loading,
    /// It became ready while the user looked at another tab.
    News,
    Failed,
}

#[derive(Clone, Debug, Default)]
pub struct TabView {
    /// Its name for a drag.
    pub key: SharedString,
    pub title: SharedString,
    pub icon: Option<Icon>,
    pub state: TabState,
    pub tip: Option<SharedString>,
}

/// A tab on its way to another place.
#[derive(Clone, Debug)]
pub struct TabDrag {
    pub key: SharedString,
    pub title: SharedString,
    /// The strip that it is from, and its place there.
    strip: SharedString,
    index: usize,
}

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx);
        div()
            .px(rems(0.6))
            .h(rems(1.6))
            .flex()
            .items_center()
            .rounded(ui.palette.corner())
            .bg(ui.palette.select)
            .text_color(ui.palette.select_ink)
            .text_size(rems(ui.size.small + 0.04))
            .font_family(ui.palette.sans())
            .font_weight(FontWeight::BOLD)
            .child(self.title.clone())
    }
}

/// Where a tab was dropped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    Before(usize),
    After(usize),
    /// Beside the tabs.
    End,
}

type Move = Rc<dyn Fn(&TabDrag, Drop, &mut Window, &mut App)>;
type Begin = Rc<dyn Fn(&mut Window, &mut App)>;
type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type Menu = Rc<dyn Fn(usize, Point<Pixels>, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct TabStrip {
    id: SharedString,
    tabs: Vec<TabView>,
    active: usize,
    pick: Pick,
    menu: Option<Menu>,
    moves: Option<(Begin, Move)>,
    /// The number of the first tab, for the keys that go to one.
    first: usize,
    add: Option<Does>,
    scroll: Option<ScrollHandle>,
}

impl TabStrip {
    pub fn new(
        id: impl Into<SharedString>,
        tabs: Vec<TabView>,
        active: usize,
        pick: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            tabs,
            active,
            pick: Rc::new(pick),
            menu: None,
            moves: None,
            first: usize::MAX,
            add: None,
            scroll: None,
        }
    }

    /// A last tab that adds another one.
    #[allow(clippy::should_implement_trait)] // It builds a strip and adds up nothing.
    pub fn add(mut self, does: impl Into<Does>) -> Self {
        self.add = Some(does.into());
        self
    }

    /// The right button on a tab.
    pub fn on_menu(
        mut self,
        menu: impl Fn(usize, Point<Pixels>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.menu = Some(Rc::new(menu));
        self
    }

    /// The tabs can be dragged. `begin` hears that one leaves its place.
    pub fn on_move(
        mut self,
        begin: impl Fn(&mut Window, &mut App) + 'static,
        end: impl Fn(&TabDrag, Drop, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.moves = Some((Rc::new(begin), Rc::new(end)));
        self
    }

    /// Show the keys of the tabs while their modifier is down.
    pub fn numbers(mut self, first: usize) -> Self {
        self.first = first;
        self
    }

    pub fn track_scroll(mut self, scroll: &ScrollHandle) -> Self {
        self.scroll = Some(scroll.clone());
        self
    }
}

impl RenderOnce for TabStrip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let palette = ui.palette;
        let id = self.id.clone();
        let tabs = self.tabs.into_iter().enumerate().map(|(index, tab)| {
            let active = index == self.active;
            let pick = Rc::clone(&self.pick);
            let menu = self.menu.clone();
            let moves = self.moves.clone();
            let drag = TabDrag {
                key: tab.key.clone(),
                title: tab.title.clone(),
                strip: id.clone(),
                index,
            };
            let number = self.first.checked_add(index);
            let number = number.and_then(|at| Command::TABS.get(at));
            let number = number.and_then(|command| ui.key(&(*command).into()));
            let number = number.filter(|key| ui.lit(key));
            let sign = match tab.state {
                TabState::Loading => Some(spinner(format!("{id}-{index}"), cx).into_any_element()),
                TabState::Failed => Some(
                    super::glyph("\u{f071}", &ui)
                        .text_color(palette.error_ink)
                        .into_any_element(),
                ),
                _ => tab
                    .icon
                    .as_ref()
                    .map(|own| icon(own, &tab.title, &ui).into_any_element()),
            };
            div()
                .id((id.clone(), index))
                .relative()
                .flex_none()
                .max_w(rems(14.))
                .h(rems(1.6))
                .px(rems(0.5))
                .flex()
                .items_center()
                .gap(rems(0.35))
                .rounded(palette.corner())
                .cursor(CursorStyle::PointingHand)
                .map(|view| {
                    if active {
                        view.bg(palette.select)
                            .text_color(palette.select_ink)
                            .font_weight(FontWeight::BOLD)
                    } else {
                        view.text_color(palette.muted)
                            .hover(move |style| style.bg(palette.raised).text_color(palette.ink))
                    }
                })
                // The key lies over the icon, so that nothing moves for it.
                .map(|view| match (number, sign) {
                    (Some(key), Some(sign)) => view.child(
                        div()
                            .relative()
                            .flex_none()
                            .child(div().opacity(0.).child(sign))
                            .child(
                                div()
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(keycap(&key, true, &ui)),
                            ),
                    ),
                    (Some(key), None) => view.child(
                        div()
                            .absolute()
                            .top(rems(-0.1))
                            .left(rems(-0.1))
                            .child(keycap(&key, true, &ui)),
                    ),
                    (None, sign) => view.children(sign),
                })
                .child(div().min_w_0().truncate().child(tab.title.clone()))
                .when(tab.state == TabState::News, |view| {
                    view.child(
                        div()
                            .flex_none()
                            .size(px(6.))
                            .rounded_full()
                            .bg(palette.accent),
                    )
                })
                .when_some(tab.tip, |view, text| view.tooltip(tip(text, None)))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    pick(index, window, cx);
                })
                .when_some(moves, |view, (begin, end)| {
                    let strip = id.clone();
                    view.on_drag(drag, move |drag, _, window, cx| {
                        begin(window, cx);
                        cx.new(|_| drag.clone())
                    })
                    .drag_over::<TabDrag>(move |style, _, _, _| {
                        style.bg(palette.accent.opacity(0.3))
                    })
                    .on_drop(move |drag: &TabDrag, window, cx| {
                        cx.stop_propagation();
                        // To the right means behind the one below the pointer.
                        let on = match drag.strip == strip && drag.index < index {
                            true => Drop::After(index),
                            false => Drop::Before(index),
                        };
                        end(drag, on, window, cx);
                    })
                })
                .when_some(menu, |view, menu| {
                    view.on_mouse_down(MouseButton::Right, move |event, window, cx| {
                        cx.stop_propagation();
                        menu(index, event.position, window, cx);
                    })
                })
        });
        let tabs = tabs.collect::<Vec<_>>();
        div()
            .id(self.id)
            .min_w_0()
            .flex()
            .items_center()
            .gap(rems(0.2))
            .text_size(rems(ui.size.small + 0.04))
            .overflow_x_scroll()
            .when_some(self.scroll, |strip, scroll| strip.track_scroll(&scroll))
            .when_some(self.moves, |strip, (_, end)| {
                strip
                    .drag_over::<TabDrag>(move |style, _, _, _| {
                        style.bg(palette.accent.opacity(0.12))
                    })
                    .on_drop(move |drag: &TabDrag, window, cx| {
                        end(drag, Drop::End, window, cx);
                    })
            })
            .children(tabs)
            .children(self.add.map(|does| Button::of(does, Kind::Tool)))
    }
}
