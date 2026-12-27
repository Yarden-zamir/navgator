//! A strip of tabs with their state.

use super::{icon, spinner, tip, Button, Kind};
use crate::ui::{Does, Ui};
use gpui::{
    div, prelude::*, px, rems, App, CursorStyle, FontWeight, IntoElement, MouseButton, Pixels,
    Point, ScrollHandle, SharedString, Window,
};
use navgator_core::item::Icon;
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
    pub title: SharedString,
    pub icon: Option<Icon>,
    pub state: TabState,
    pub tip: Option<SharedString>,
}

type Pick = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type Menu = Rc<dyn Fn(usize, Point<Pixels>, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct TabStrip {
    id: SharedString,
    tabs: Vec<TabView>,
    active: usize,
    pick: Pick,
    menu: Option<Menu>,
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
                .children(sign)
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
            .children(tabs)
            .children(self.add.map(|does| Button::of(does, Kind::Tool)))
    }
}
