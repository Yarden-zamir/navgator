//! The right pane: the tabs of the selected item and what they show.
//!
//! This version draws every block as plain text. It stands in for the real
//! preview and shows how to talk to the shell.

use crate::{
    components::{
        glyph, item_icon, problem_card, spinner, tag, tip, Button, Kind, Pane, TabState, TabStrip,
        TabView,
    },
    theme::MONO,
    ui::Ui,
};
use gpui::{
    div, prelude::*, rems, AnyElement, App, Context, Div, EventEmitter, FocusHandle, Focusable,
    MouseButton, ScrollHandle, Task, Window,
};
use navgator_core::{
    command::Command,
    doc::{Block, Doc, Node},
    host::{Host, Preview, TabOf},
    item::{Item, ItemId},
    plugin::Cancel,
    problem::Problem,
};
use std::{sync::Arc, time::Duration};

/// A held arrow key passes many items. Load when the selection rests.
const REST: Duration = Duration::from_millis(120);

/// What the preview asks of the shell. Actions go through `Ui::run`.
#[derive(Clone, Debug, PartialEq)]
pub enum PreviewEvent {
    /// The user clicked in here.
    Focus,
    /// Select this item in the list.
    Go(ItemId),
    /// Open this address in the browser.
    Url(String),
}

pub struct PreviewPane {
    host: Arc<Host>,
    focus: FocusHandle,
    pub focused: bool,
    pub item: Option<Arc<Item>>,
    pub tabs: Vec<TabOf>,
    pub active: usize,
    pub doc: Option<Arc<Doc>>,
    pub problem: Option<Problem>,
    pub loading: bool,
    cancel: Cancel,
    /// Grows with each load, so that a late answer is no answer.
    turn: u64,
    scroll: ScrollHandle,
    _rest: Option<Task<()>>,
}

impl EventEmitter<PreviewEvent> for PreviewPane {}

impl Focusable for PreviewPane {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl PreviewPane {
    pub fn new(host: Arc<Host>, _: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            host,
            focus: cx.focus_handle(),
            focused: false,
            item: None,
            tabs: Vec::new(),
            active: 0,
            doc: None,
            problem: None,
            loading: false,
            cancel: Cancel::default(),
            turn: 0,
            scroll: ScrollHandle::new(),
            _rest: None,
        }
    }

    /// The selection moved, or the selected item has news.
    pub fn show(&mut self, item: Option<Arc<Item>>, _: &mut Window, cx: &mut Context<Self>) {
        if item == self.item {
            return;
        }
        let same = match (&item, &self.item) {
            (Some(new), Some(old)) => new.id == old.id,
            _ => false,
        };
        self.item = item;
        let tabs = self.item.as_ref().map(|item| self.host.tabs(item));
        self.tabs = tabs.unwrap_or_default();
        if !same {
            self.active = 0;
            self.doc = None;
            self.problem = None;
            self.scroll.set_offset(gpui::Point::default());
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self.cancel.cancel();
        self.loading = !self.tabs.is_empty();
        cx.notify();
        self._rest = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(REST).await;
            // The pane went away with its window.
            let _ = this.update(cx, |this, cx| this.load(cx));
        }));
    }

    /// The panel is on the screen, or not. Websites sleep while it is not.
    pub fn visible(&mut self, _visible: bool, _: &mut Context<Self>) {}

    /// Commands for the preview. `false` when it is none of them.
    pub fn command(&mut self, command: Command, _: &mut Window, cx: &mut Context<Self>) -> bool {
        let count = self.tabs.len();
        match command {
            Command::NextTab if count > 0 => self.open((self.active + 1) % count, cx),
            Command::PreviousTab if count > 0 => self.open((self.active + count - 1) % count, cx),
            Command::ReloadPreview => self.load(cx),
            Command::NextTab | Command::PreviousTab => {}
            _ => return false,
        }
        true
    }

    /// Scroll by lines while the preview has the keyboard.
    pub fn scroll_by(&mut self, lines: f32, window: &Window, cx: &mut Context<Self>) {
        let mut offset = self.scroll.offset();
        offset.y = (offset.y - window.rem_size() * (lines * 1.5))
            .clamp(-self.scroll.max_offset().y, gpui::px(0.));
        self.scroll.set_offset(offset);
        cx.notify();
    }

    fn open(&mut self, at: usize, cx: &mut Context<Self>) {
        self.active = at;
        self.doc = None;
        self.problem = None;
        self.scroll.set_offset(gpui::Point::default());
        self.load(cx);
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.cancel.cancel();
        self.turn += 1;
        let turn = self.turn;
        let (Some(item), Some(tab)) = (&self.item, self.tabs.get(self.active)) else {
            self.loading = false;
            return;
        };
        self.loading = true;
        let (send, mut news) = tokio::sync::mpsc::unbounded_channel();
        // A closed channel means that nobody waits for this preview.
        self.cancel = self.host.preview(item, tab, move |answer| {
            let _ = send.send(answer);
        });
        cx.spawn(async move |this, cx| {
            while let Some(answer) = news.recv().await {
                let kept = this.update(cx, |this, cx| {
                    let kept = this.turn == turn;
                    if kept {
                        this.answer(answer);
                        cx.notify();
                    }
                    kept
                });
                if !kept.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn answer(&mut self, answer: Preview) {
        match answer {
            Preview::Doc { doc, .. } => self.doc = Some(doc),
            Preview::Done(result) => {
                self.loading = false;
                self.problem = result.err();
            }
        }
    }

    // ---------------------------------------------------------------- draw

    fn header(&self, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let palette = ui.palette;
        let row = div()
            .size_full()
            .px(rems(ui.size.pane))
            .flex()
            .items_center()
            .gap(rems(0.6));
        let Some(item) = &self.item else {
            return row.child("Nothing selected");
        };
        let tabs = self.tabs.iter().enumerate().map(|(index, tab)| TabView {
            title: tab.tab.title.clone().into(),
            icon: tab.tab.icon.clone(),
            state: match index == self.active {
                true if self.problem.is_some() => TabState::Failed,
                true if self.loading => TabState::Loading,
                _ => TabState::Ready,
            },
            tip: None,
        });
        let strip = TabStrip::new("tabs", tabs.collect(), self.active, {
            let pick = cx.listener(|this: &mut Self, at: &usize, _, cx| {
                cx.emit(PreviewEvent::Focus);
                this.open(*at, cx);
            });
            move |at, window, cx| pick(&at, window, cx)
        });
        row.child(item_icon(item, None, ui))
            .child(
                div()
                    .flex_shrink(1.)
                    .min_w(rems(3.))
                    .truncate()
                    .text_size(rems(ui.size.text + 0.1))
                    .font_weight(palette.strong())
                    .child(item.name.clone()),
            )
            .child(div().flex_1().min_w_0().child(strip))
            .child(Button::of(Command::CopyPath, Kind::Tool))
            .when(item.url.is_some(), |row| {
                row.child(Button::of(Command::OpenPage, Kind::Tool))
            })
            .child(Button::of(Command::Actions, Kind::Tool))
            .child(Button::of(Command::WidePreview, Kind::Tool))
    }

    fn body(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let blocks = self.doc.iter().flat_map(|doc| &doc.blocks);
        let blocks = blocks.map(|block| plain(block, ui)).collect::<Vec<_>>();
        let waiting = self.loading && self.doc.is_none();
        div()
            .id("preview-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(rems(ui.size.pane + 0.3))
            .flex()
            .flex_col()
            .gap(rems(0.6))
            .children(self.item.as_ref().map(|item| self.place(item, ui)))
            .when(waiting, |page| page.child(spinner("loading", cx)))
            .children(self.problem.as_ref().map(|problem| {
                let this = cx.weak_entity();
                let again = move |_: &mut Window, cx: &mut App| {
                    let _ = this.update(cx, |this, cx| this.load(cx));
                };
                problem_card(problem, Some(Box::new(again)), ui)
            }))
            .children(blocks)
            .into_any_element()
    }

    /// Where it is, and what the user said about it.
    fn place(&self, item: &Item, ui: &Ui) -> Div {
        let path = item.path.as_deref().or(item.url.as_deref());
        let note = self
            .host
            .catalog()
            .get(&item.id)
            .and_then(|entry| entry.note.clone());
        div()
            .flex()
            .flex_col()
            .gap(rems(0.35))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rems(0.4))
                    .children(path.map(|path| {
                        div()
                            .font_family(MONO)
                            .text_size(rems(ui.size.small))
                            .text_color(ui.palette.muted)
                            .pr(rems(0.4))
                            .child(self.host.world().show_path(path))
                    }))
                    .children(item.tags.iter().map(|name| tag(name, false, ui)))
                    .child(Button::of(Command::EditTags, Kind::Tool))
                    .child(Button::of(Command::EditNote, Kind::Tool)),
            )
            .children(note.map(|note| {
                div()
                    .id("note")
                    .flex()
                    .gap(rems(0.4))
                    .child(glyph("\u{f249}", ui).text_color(ui.palette.muted))
                    .child(note)
                    .tooltip(tip("Your note", Some(Command::EditNote.into())))
            }))
    }
}

/// The words of a block.
fn plain(block: &Block, ui: &Ui) -> Div {
    let small = || {
        div()
            .font_family(MONO)
            .text_size(rems(ui.size.small + 0.04))
    };
    match block {
        Block::Title { text } => div()
            .text_size(rems(1.3))
            .font_weight(ui.palette.strong())
            .child(text.clone()),
        Block::Note { text } => div().text_color(ui.palette.muted).child(text.clone()),
        Block::Markdown { text, .. } => div().max_w(rems(52.)).child(text.clone()),
        Block::Facts { facts } => small()
            .flex()
            .flex_wrap()
            .gap(rems(1.))
            .text_color(ui.palette.muted)
            .children(facts.iter().map(|fact| fact.text.clone())),
        Block::Lines { lines } => small().children(lines.iter().map(|line| {
            let text = line.iter().map(|span| span.text.as_str());
            div().whitespace_nowrap().child(text.collect::<String>())
        })),
        Block::Rows { title, rows } => div()
            .children(
                title
                    .clone()
                    .map(|title| div().font_weight(ui.palette.strong()).child(title)),
            )
            .children(rows.iter().map(|row| div().child(row.text.clone()))),
        Block::Tree { nodes } => {
            let mut lines = Vec::new();
            names(nodes, 0, &mut lines);
            small().children(lines)
        }
        Block::Site(site) => div().child(site.url.clone()),
        Block::Image { .. } => div(),
    }
}

fn names(nodes: &[Node], depth: usize, lines: &mut Vec<String>) {
    for node in nodes {
        let end = if node.folder { "/" } else { "" };
        lines.push(format!("{}{}{end}", "  ".repeat(depth), node.name));
        names(&node.children, depth + 1, lines);
    }
}

impl Render for PreviewPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let header = self.header(&ui, cx);
        let body = self.body(&ui, cx);
        div()
            .id("preview")
            .size_full()
            .track_focus(&self.focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Focus)),
            )
            .child(Pane::new("preview-pane", self.focused, header, body))
    }
}
