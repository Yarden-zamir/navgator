//! Buttons. Each one is bound to a command or an action and shows its key.

use super::{icon, keycap, tip};
use crate::{
    theme::{Palette, Shadow, Shapes},
    ui::{Does, Ui},
};
use gpui::{div, prelude::*, rems, App, ClickEvent, CursorStyle, FontWeight, SharedString, Window};
use navgator_core::{command::Where, item::Icon};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// With a border and its key.
    Plain,
    /// The one that Enter presses.
    Primary,
    /// Cannot be undone.
    Danger,
    /// Only an icon. The name and the key show on hover, and the key also
    /// while its modifiers are held.
    Tool,
    /// The key, then the name, without a border.
    Hint,
}

type Click = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    id: SharedString,
    kind: Kind,
    does: Option<Does>,
    icon: Option<Icon>,
    title: SharedString,
    label: Option<SharedString>,
    on: bool,
    click: Option<Click>,
    within: Option<&'static [Where]>,
}

impl Button {
    pub fn of(does: impl Into<Does>, kind: Kind) -> Self {
        let does = does.into();
        let title = does.title();
        Self {
            id: format!("do-{}", does.id()).into(),
            kind,
            icon: does.icon(),
            label: (kind != Kind::Tool).then(|| title.clone()),
            title,
            does: Some(does),
            on: false,
            click: None,
            within: None,
        }
    }

    /// A button for something that no command does.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>, kind: Kind) -> Self {
        let label = label.into();
        Self {
            id: id.into(),
            kind,
            does: None,
            icon: None,
            title: label.clone(),
            label: Some(label),
            on: false,
            click: None,
            within: None,
        }
    }

    /// Say something else than the name of the command.
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// What the tooltip says.
    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = title.into();
        self
    }

    pub fn icon(mut self, icon: Option<Icon>) -> Self {
        self.icon = icon;
        self
    }

    /// Show only a key that works where these places count, the inner one first.
    pub fn within(mut self, places: &'static [Where]) -> Self {
        self.within = Some(places);
        self
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub fn on_click(
        mut self,
        click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.click = Some(Rc::new(click));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let palette = ui.palette;
        let key = self.does.as_ref().and_then(|does| match self.within {
            Some(places) => ui.key_within(does, places),
            None => ui.key(does),
        });
        let lit = key.as_ref().is_some_and(|key| ui.lit(key));
        let (does, click) = (self.does.clone(), self.click);
        let sign = self.icon.as_ref().map(|own| icon(own, &self.title, &ui));
        let base = div()
            .id(self.id)
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_size(rems(ui.size.small))
            .cursor(CursorStyle::PointingHand)
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                match (&click, &does) {
                    (Some(click), _) => click(event, window, cx),
                    (None, Some(does)) => Ui::run(does, window, cx),
                    (None, None) => {}
                }
            });
        match self.kind {
            Kind::Tool => base
                .h(rems(1.55))
                // Room for the key beside the icon, so that nothing moves when
                // it shows.
                .min_w(rems(2.6))
                .justify_center()
                .rounded(palette.corner())
                .text_color(palette.muted)
                .when(self.on, |button| {
                    button
                        .bg(palette.accent.opacity(0.16))
                        .text_color(palette.accent)
                })
                .hover(move |style| style.bg(palette.raised).text_color(palette.ink))
                .tooltip(tip(self.title, self.does))
                .children(sign)
                .children(self.label)
                .children(key.filter(|_| lit).map(|key| keycap(&key, true, &ui))),
            Kind::Hint => base
                .gap(rems(0.3))
                .rounded(palette.corner())
                .text_color(palette.bar_ink)
                .hover(move |style| style.text_color(palette.accent))
                .children(key.map(|key| keycap(&key, lit, &ui)))
                .children(self.label),
            Kind::Plain | Kind::Primary | Kind::Danger => {
                let (fill, ink) = match self.kind {
                    Kind::Primary => (palette.accent, palette.accent_ink),
                    Kind::Danger => (palette.error_ink, palette.surface),
                    _ => (palette.surface, palette.ink),
                };
                base.h(rems(1.7))
                    .px(rems(0.6))
                    .gap(rems(0.4))
                    .bg(fill)
                    .text_color(ink)
                    .outlined(&palette)
                    .when(self.kind != Kind::Plain && !palette.cards, |button| {
                        button.border_color(fill)
                    })
                    .when(palette.cards, |button| button.font_weight(FontWeight::BOLD))
                    .hover(hover(self.kind, palette))
                    .children(sign)
                    .children(self.label)
                    .children(key.map(|key| keycap(&key, lit, &ui)))
            }
        }
    }
}

fn hover(kind: Kind, palette: Palette) -> impl Fn(gpui::StyleRefinement) -> gpui::StyleRefinement {
    move |style| {
        if palette.shadow == Shadow::Hard {
            style.shadow(palette.hard_shadow(3., palette.shade))
        } else if kind == Kind::Plain {
            style.bg(palette.raised).border_color(palette.muted)
        } else {
            style.opacity(0.88)
        }
    }
}
