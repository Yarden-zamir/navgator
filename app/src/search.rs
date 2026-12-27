//! The search box: finished filters as chips, then the text field, and what
//! can follow at the cursor.

use crate::{
    components::{glyph, input, tag},
    theme::Shapes,
    ui::Ui,
};
use gpui::{
    div, prelude::*, px, rems, AnyElement, Context, CursorStyle, Entity, EventEmitter, MouseButton,
    MouseDownEvent, Pixels, Point, SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use navgator_core::{
    catalog::Catalog,
    command::{Chord, Mods},
    list::{self, Completion},
};
use std::sync::Arc;

const SHOWN: usize = 7;

/// The user changed the text.
pub struct Changed;

/// The right button was pressed on this filter.
pub struct ChipMenu(pub String, pub Point<Pixels>);

pub struct Search {
    pub input: Entity<InputState>,
    /// Finished filters, such as `#maps`.
    pub chips: Vec<String>,
    typed: String,
    pub options: Vec<Completion>,
    picked: usize,
    catalog: Arc<Catalog>,
    _changes: Subscription,
}

impl EventEmitter<Changed> for Search {}
impl EventEmitter<ChipMenu> for Search {}

impl Search {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Search   # tag   @ folder   > command")
        });
        let changes = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                let typed = input.read(cx).value().to_string();
                if typed != this.typed {
                    this.typed = typed;
                    this.settle(window, cx);
                    this.suggest(cx);
                    cx.emit(Changed);
                    cx.notify();
                }
            }
        });
        Self {
            input,
            chips: Vec::new(),
            typed: String::new(),
            options: Vec::new(),
            picked: 0,
            catalog: Arc::default(),
            _changes: changes,
        }
    }

    pub fn set_catalog(&mut self, catalog: &Arc<Catalog>) {
        self.catalog = Arc::clone(catalog);
    }

    /// The whole query.
    pub fn text(&self) -> String {
        let mut text = self.before();
        text.push_str(&self.typed);
        text
    }

    /// What the list looks for. A filter that the user only begins, such as
    /// `#m`, would find nothing and empty the list below its own options.
    pub fn asked(&self) -> String {
        let mut text = self.text();
        if let Some(option) = self.options.first() {
            let word = option.range.clone();
            if !self
                .options
                .iter()
                .any(|one| one.text == text[word.clone()])
            {
                text.replace_range(word, "");
            }
        }
        text.trim().to_string()
    }

    fn before(&self) -> String {
        self.chips.iter().map(|chip| format!("{chip} ")).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.chips.is_empty() && self.typed.is_empty()
    }

    /// The text after `>`, which searches commands instead of items.
    pub fn command(&self) -> Option<&str> {
        self.typed
            .strip_prefix('>')
            .filter(|_| self.chips.is_empty())
    }

    /// Only the list calls this, and it reads the new text at once. An event
    /// would come later, after what the caller does next.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.chips.clear();
        self.set_typed(text.to_string(), window, cx);
        self.settle(window, cx);
        self.options.clear();
        cx.notify();
    }

    fn set_typed(&mut self, typed: String, window: &mut Window, cx: &mut Context<Self>) {
        self.typed.clone_from(&typed);
        self.input
            .update(cx, |input, cx| input.set_value(typed, window, cx));
    }

    /// Add a filter, or take it away when it is there.
    pub fn toggle(&mut self, term: &str, window: &mut Window, cx: &mut Context<Self>) {
        match self.chips.iter().position(|chip| chip == term) {
            Some(at) => {
                self.chips.remove(at);
            }
            None => self.chips.push(term.to_string()),
        }
        self.options.clear();
        let _ = window;
        cx.emit(Changed);
        cx.notify();
    }

    /// Take a filter away and add another one, unless it is there.
    pub fn swap(
        &mut self,
        off: Option<String>,
        on: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chips.retain(|chip| Some(chip) != off.as_ref());
        if let Some(on) = on.filter(|on| !self.chips.contains(on)) {
            self.toggle(&on, window, cx);
        } else {
            self.options.clear();
            cx.emit(Changed);
            cx.notify();
        }
    }

    /// Finished filters leave the text and become chips.
    fn settle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command().is_some() {
            return;
        }
        let (chips, rest) = split(&self.typed);
        if chips.is_empty() {
            return;
        }
        for chip in chips {
            if !self.chips.contains(&chip) {
                self.chips.push(chip);
            }
        }
        self.set_typed(rest, window, cx);
    }

    fn suggest(&mut self, cx: &mut Context<Self>) {
        self.picked = 0;
        self.options.clear();
        if self.typed.is_empty() || self.command().is_some() {
            return;
        }
        let cursor = self.input.read(cx).cursor().min(self.typed.len());
        let before = self.before().len();
        self.options = list::complete(&self.catalog, &self.text(), before + cursor);
        self.options.truncate(SHOWN);
    }

    /// There are options to choose from, and the arrow keys belong to them.
    /// A word that is complete already needs none.
    pub fn choosing(&self) -> bool {
        match self.options.as_slice() {
            [] => false,
            [only] => !self.typed.ends_with(&only.text),
            _ => true,
        }
    }

    fn accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(option) = self.options.get(at).cloned() else {
            return;
        };
        let before = self.before().len();
        let range = option.range.start.saturating_sub(before)..option.range.end - before;
        let mut typed = self.typed.clone();
        typed.replace_range(range, &option.text);
        // `lang:` waits for its value; anything else is finished.
        if !option.text.ends_with(':') && !typed.ends_with(' ') {
            typed.push(' ');
        }
        self.set_typed(typed, window, cx);
        self.settle(window, cx);
        self.suggest(cx);
        cx.emit(Changed);
        cx.notify();
    }

    /// Keys that the box needs before the list gets them.
    pub fn on_key(&mut self, chord: &Chord, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let plain = chord.mods == Mods::default();
        let cmd = chord.mods
            == Mods {
                cmd: true,
                ..Mods::default()
            };
        let choosing = self.choosing();
        match chord.key.as_str() {
            "backspace" if self.typed.is_empty() && !self.chips.is_empty() && (plain || cmd) => {
                if cmd {
                    self.chips.clear();
                } else {
                    self.chips.pop();
                }
                self.options.clear();
                cx.emit(Changed);
            }
            "up" if plain && choosing => {
                self.picked = self.picked.checked_sub(1).unwrap_or(self.options.len() - 1);
            }
            "down" if plain && choosing => self.picked = (self.picked + 1) % self.options.len(),
            "tab" if plain && choosing => self.accept(self.picked, window, cx),
            "enter" if plain && choosing => self.accept(self.picked, window, cx),
            "escape" if plain && choosing => self.options.clear(),
            _ => return false,
        }
        cx.notify();
        true
    }

    /// The list of options, to hang below the box.
    pub fn popover(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.choosing() {
            return None;
        }
        let ui = Ui::get(cx).clone();
        let palette = ui.palette;
        let rows = self.options.iter().enumerate().map(|(index, option)| {
            crate::components::row(("option", index), index == self.picked, true, &ui)
                .child(
                    match option.text.trim_start_matches('!').strip_prefix('#') {
                        Some(name) => tag(name, false, &ui).into_any_element(),
                        None => div().child(option.text.clone()).into_any_element(),
                    },
                )
                .child(
                    div()
                        .flex_1()
                        .text_right()
                        .text_size(rems(ui.size.small))
                        .opacity(0.8)
                        .child(option.about.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.accept(index, window, cx);
                }))
        });
        Some(
            div()
                .id("options")
                .occlude()
                .w(rems(22.))
                .card(&palette)
                .py(rems(0.25))
                .children(rows)
                .into_any_element(),
        )
    }

    fn chip(&self, index: usize, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        let text = &self.chips[index];
        let body = match text.strip_prefix('#') {
            Some(name) => tag(name, true, ui),
            None => div()
                .flex()
                .items_center()
                .gap(rems(0.3))
                .px(rems(0.4))
                .text_size(rems(ui.size.small))
                .rounded(palette.corner())
                .bg(palette.hit)
                .text_color(palette.ink)
                .child(text.clone()),
        };
        body.child("×")
            .id(SharedString::from(format!("chip-{index}")))
            .cursor(CursorStyle::PointingHand)
            .hover(|style| style.opacity(0.75))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some(term) = this.chips.get(index).cloned() {
                        cx.emit(ChipMenu(term, event.position));
                    }
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if let Some(term) = this.chips.get(index).cloned() {
                    this.toggle(&term, window, cx);
                }
            }))
            .into_any_element()
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let palette = ui.palette;
        let chips = (0..self.chips.len())
            .map(|index| self.chip(index, &ui, cx))
            .collect::<Vec<_>>();
        div()
            .size_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(rems(0.3))
            .text_color(palette.ink)
            .when(self.is_empty(), |field| {
                field.child(glyph("\u{f002}", &ui).text_color(palette.muted))
            })
            .children(chips)
            .child(
                div()
                    .flex_1()
                    .min_w(px(60.))
                    .text_size(rems(ui.size.text + 0.1))
                    .child(input(&self.input)),
            )
    }
}

/// Take the finished filters out of a text: those with a space behind them.
fn split(text: &str) -> (Vec<String>, String) {
    let (mut chips, mut rest) = (Vec::new(), text.to_string());
    for chip in list::chips(text).into_iter().rev() {
        chips.insert(0, text[chip.range.clone()].to_string());
        // The space behind it goes too.
        rest.replace_range(chip.range.start..chip.range.end + 1, "");
    }
    (chips, rest)
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn finished_filters_become_chips() {
        let parts = |text: &str| {
            let (chips, rest) = split(text);
            (chips.join(" "), rest)
        };
        let same = |chips: &str, rest: &str| (chips.to_string(), rest.to_string());
        assert_eq!(parts("#maps"), same("", "#maps"));
        assert_eq!(parts("#maps "), same("#maps", ""));
        assert_eq!(parts("tide #maps x"), same("#maps", "tide x"));
        assert_eq!(parts("lang: x"), same("", "lang: x"));
        assert_eq!(
            parts("@\"two words\" !is:fork "),
            same("@\"two words\" !is:fork", "")
        );
        assert_eq!(parts("@\"two words"), same("", "@\"two words"));
        assert_eq!(parts("tide pool "), same("", "tide pool "));
    }
}
