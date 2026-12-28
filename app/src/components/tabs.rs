//! A strip of tabs with their state.

use super::{glyph, icon, keycap, spinner};
use crate::{
    theme::{Presses, Shapes},
    ui::Ui,
};
use gpui::{
    div, prelude::*, px, rems, App, Context, IntoElement, Pixels, Point, ScrollHandle,
    SharedString, Window,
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
}

/// A tab on its way to another place.
#[derive(Clone, Debug)]
pub struct TabDrag {
    pub key: SharedString,
    title: SharedString,
    /// The strip that it is from, and its place there.
    strip: SharedString,
    index: usize,
}

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx);
        let palette = &ui.palette;
        div()
            .px(rems(0.6))
            .h(rems(1.6))
            .flex()
            .items_center()
            .rounded(palette.corner())
            .bg(palette.select)
            .text_color(palette.select_ink)
            .text_size(rems(ui.size.small + 0.04))
            .font_family(palette.sans)
            .bold()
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

/// What `Context::listener` makes.
type Hear<E> = Rc<dyn Fn(&E, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct TabMoves {
    /// A tab leaves its place.
    pub begin: Hear<TabDrag>,
    pub end: Hear<(SharedString, Drop)>,
}

#[derive(IntoElement)]
pub struct TabStrip {
    pub id: SharedString,
    pub tabs: Vec<TabView>,
    /// `None` when something else shows than a tab.
    pub active: Option<usize>,
    /// The number of the first tab, for the keys that go to one. They show
    /// while their modifier is down.
    pub first: usize,
    pub scroll: ScrollHandle,
    pub pick: Hear<usize>,
    /// The right button on a tab.
    pub menu: Hear<(usize, Point<Pixels>)>,
    /// The tabs can be dragged.
    pub moves: Option<TabMoves>,
}

impl TabStrip {
    fn tab(&self, index: usize, tab: &TabView, cx: &App) -> impl IntoElement {
        let ui = Ui::get(cx);
        let palette = ui.palette;
        let (pick, menu) = (Rc::clone(&self.pick), Rc::clone(&self.menu));
        let number = Command::TABS.get(self.first + index);
        let number = number.and_then(|command| ui.key(&(*command).into()));
        let number = number.filter(|key| ui.lit(key)).map(|key| keycap(&key, true, ui));
        let sign = match tab.state {
            TabState::Loading => {
                Some(spinner(format!("{}-{index}", self.id), cx).into_any_element())
            }
            TabState::Failed => {
                Some(glyph("\u{f071}", ui).text_color(palette.error_ink).into_any_element())
            }
            _ => tab.icon.as_ref().map(|own| icon(own, &tab.title, ui).into_any_element()),
        };
        // The key lies over the icon, so that nothing moves for it.
        let sign = match (number, sign) {
            (Some(key), Some(sign)) => Some(
                div()
                    .relative()
                    .flex_none()
                    .child(div().opacity(0.).child(sign))
                    .child(div().cover().middle().child(key))
                    .into_any_element(),
            ),
            (Some(key), None) => {
                let corner = div().absolute().top(rems(-0.1)).left(rems(-0.1));
                Some(corner.child(key).into_any_element())
            }
            (None, sign) => sign,
        };
        let view = div()
            .id((self.id.clone(), index))
            .relative()
            .flex_none()
            .max_w(rems(14.))
            .h(rems(1.6))
            .px(rems(0.5))
            .across(0.35)
            .rounded(palette.corner())
            .cursor_pointer()
            .when_else(
                self.active == Some(index),
                |view| view.bg(palette.select).text_color(palette.select_ink).bold(),
                |view| {
                    view.text_color(palette.muted)
                        .hover(move |style| style.bg(palette.raised).text_color(palette.ink))
                },
            )
            .children(sign)
            .child(div().min_w_0().truncate().child(tab.title.clone()))
            .when(tab.state == TabState::News, |view| {
                view.child(div().flex_none().size(px(6.)).rounded_full().bg(palette.accent))
            })
            .on_click(move |_, window, cx| {
                cx.stop_propagation();
                pick(&index, window, cx);
            })
            .on_right(move |place, window, cx| menu(&(index, *place), window, cx));
        let Some(TabMoves { begin, end }) = self.moves.clone() else {
            return view;
        };
        let strip = self.id.clone();
        let drag =
            TabDrag { key: tab.key.clone(), title: tab.title.clone(), strip: strip.clone(), index };
        view.on_drag(drag, move |drag, _, window, cx| {
            begin(drag, window, cx);
            cx.new(|_| drag.clone())
        })
        .drag_over::<TabDrag>(move |style, _, _, _| style.bg(palette.accent.opacity(0.3)))
        .on_drop(move |drag: &TabDrag, window, cx| {
            cx.stop_propagation();
            // To the right means behind the one below the pointer.
            let on = match drag.strip == strip && drag.index < index {
                true => Drop::After(index),
                false => Drop::Before(index),
            };
            end(&(drag.key.clone(), on), window, cx);
        })
    }
}

impl RenderOnce for TabStrip {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = Ui::get(cx);
        let accent = ui.palette.accent;
        let tabs = self.tabs.iter().enumerate();
        let tabs = tabs.map(|(index, tab)| self.tab(index, tab, cx)).collect::<Vec<_>>();
        div()
            .id(self.id)
            .min_w_0()
            .across(0.2)
            .text_size(rems(ui.size.small + 0.04))
            .overflow_x_scroll()
            .track_scroll(&self.scroll)
            .when_some(self.moves, |strip, TabMoves { end, .. }| {
                strip
                    .drag_over::<TabDrag>(move |style, _, _, _| style.bg(accent.opacity(0.12)))
                    .on_drop(move |drag: &TabDrag, window, cx| {
                        end(&(drag.key.clone(), Drop::End), window, cx);
                    })
            })
            .children(tabs)
    }
}
