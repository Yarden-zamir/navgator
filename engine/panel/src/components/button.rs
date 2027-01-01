//! Buttons. Each one is bound to a command or an action and shows its key.

use super::{icon, keycap, tip};
use crate::{
    theme::{Shadow, Shapes},
    ui::{Does, Ui},
};
use gpui::{div, prelude::*, rems, App, ClickEvent, SharedString, Window};
use navgator_core::{
    command::{Command, Where},
    item::Icon,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// With a border and its key.
    #[default]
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

type Click = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement, Default)]
pub struct Button {
    id: SharedString,
    kind: Kind,
    does: Option<Does>,
    icon: Option<Icon>,
    title: SharedString,
    label: Option<SharedString>,
    on: bool,
    /// There is nothing to do with it now.
    off: bool,
    click: Option<Click>,
    within: Option<&'static [Where]>,
    /// This key presses it now, whatever it does.
    pressed_by: Option<Command>,
}

impl Button {
    pub fn of(does: impl Into<Does>, kind: Kind) -> Self {
        let does = does.into();
        let label = (kind != Kind::Tool).then(|| does.title());
        Self {
            id: format!("do-{}", does.id()).into(),
            kind,
            icon: does.icon(),
            title: does.title(),
            label,
            does: Some(does),
            ..Self::default()
        }
    }

    /// A button for something that no command does.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>, kind: Kind) -> Self {
        let label = label.into();
        Self { id: id.into(), kind, title: label.clone(), label: Some(label), ..Self::default() }
    }

    /// The same, but only an icon.
    pub fn tool(id: impl Into<SharedString>, title: &'static str, sign: &str) -> Self {
        let icon = Icon::glyph(sign);
        Self { id: id.into(), kind: Kind::Tool, title: title.into(), icon, ..Self::default() }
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

    pub fn pressed_by(mut self, command: Option<Command>) -> Self {
        self.pressed_by = command;
        self
    }

    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    pub fn off(mut self, off: bool) -> Self {
        self.off = off;
        self
    }

    pub fn on_click(
        mut self,
        click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.click = Some(Box::new(click));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = Ui::get(cx);
        let palette = ui.palette;
        let pressed_by = self.pressed_by.and_then(|command| ui.key(&command.into()));
        let key = self.does.as_ref().filter(|_| !self.off).and_then(|does| match self.within {
            Some(places) => ui.key_within(does, places),
            None => ui.key(does),
        });
        let key = pressed_by.or(key);
        let lit = key.as_ref().is_some_and(|key| ui.lit(key));
        let cap = key.map(|key| keycap(&key, lit, ui));
        let sign = self.icon.as_ref().map(|own| icon(own, &self.title, ui));
        let (does, click) = match self.off {
            true => (None, None),
            false => (self.does.clone(), self.click),
        };
        let base = div()
            .id(self.id)
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .small(ui)
            .when(!self.off, |button| button.cursor_pointer())
            .when(self.off, |button| button.opacity(0.5))
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                match (&click, &does) {
                    (Some(click), _) => click(event, window, cx),
                    (None, Some(does)) => Ui::run(does, window, cx),
                    (None, None) => {}
                }
            });
        let (fill, ink) = match self.kind {
            Kind::Tool => {
                return base
                    .h(rems(1.55))
                    // Room for the key beside the icon, so that nothing moves
                    // when it shows.
                    .min_w(rems(2.6))
                    .justify_center()
                    .rounded(palette.corner())
                    .text_color(palette.muted)
                    .when(self.on, |button| {
                        button.bg(palette.accent.opacity(0.16)).text_color(palette.accent)
                    })
                    .hover(move |style| style.bg(palette.raised).text_color(palette.ink))
                    .tooltip(tip(self.title, self.does))
                    .children(sign)
                    .children(self.label)
                    .children(cap.filter(|_| lit));
            }
            Kind::Hint => {
                return base
                    .gap(rems(0.3))
                    .rounded(palette.corner())
                    .text_color(palette.bar_ink)
                    .hover(move |style| style.text_color(palette.accent))
                    .children(cap)
                    .children(self.label)
            }
            Kind::Plain => (palette.surface, palette.ink),
            Kind::Primary => (palette.accent, palette.accent_ink),
            Kind::Danger => (palette.error_ink, palette.surface),
        };
        let plain = self.kind == Kind::Plain;
        base.h(rems(1.7))
            .px(rems(0.6))
            .gap(rems(0.4))
            .bg(fill)
            .text_color(ink)
            .outlined(&palette)
            .when(!plain && !palette.cards, |button| button.border_color(fill))
            .when(palette.cards, Shapes::bold)
            .hover(move |style| match palette.shadow {
                Shadow::Hard => style.shadow(palette.hard_shadow(3., palette.shade)),
                _ if plain => style.bg(palette.raised).border_color(palette.muted),
                _ => style.opacity(0.88),
            })
            .children(sign)
            .children(self.label)
            .children(cap)
    }
}
