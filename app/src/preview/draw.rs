//! Draws the pane and each piece of a document.

use super::{
    pieces::{self, Branch, Piece},
    rows::To,
    strip::{Phase, Slot},
    PreviewEvent, PreviewPane,
};
use crate::{
    components::{
        glyph, icon, item_icon, language, problem_card, row, spinner, tag, tip, Button, Drop, Kind,
        Pane, TabState, TabStrip, TabView,
    },
    context::Spot,
    pictures::Subject,
    preview::live::State,
    theme::MONO,
    ui::Ui,
};
use gpui::{
    div, img, list, prelude::*, rems, AnyElement, Context, Div, FontWeight, HighlightStyle,
    ImageSource, MouseButton, MouseDownEvent, SharedString, Stateful, StyleRefinement, StyledText,
    Window,
};
use gpui_component::{scroll::ScrollableElement as _, text::TextView};
use navgator_core::{
    command::Command,
    doc::{Fact, Link, Row, Span, Tone},
    item::{Icon, Item},
};
use std::{rc::Rc, sync::Arc};

/// Longer lines are hard to read.
const COLUMN: f32 = 52.;

impl PreviewPane {
    pub(super) fn tab_state(&self, slot: &Slot, cx: &gpui::App) -> TabState {
        if matches!(slot.phase, Phase::Failed(_)) {
            return TabState::Failed;
        }
        let site = slot.site().filter(|_| slot.fresh);
        match site.and_then(|site| self.sites.read(cx).state(&site.url)) {
            Some(State::Loading) => return TabState::Loading,
            Some(State::Failed(_)) => return TabState::Failed,
            _ => {}
        }
        match slot.phase {
            // An older state is on the screen, so nobody waits.
            Phase::Loading if slot.doc.is_none() => TabState::Loading,
            _ if slot.news => TabState::News,
            _ => TabState::Ready,
        }
    }

    fn header(&self, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let row = div()
            .size_full()
            .px(rems(ui.size.pane))
            .flex()
            .items_center()
            .gap(rems(0.6));
        let Some(item) = &self.item else {
            return row.child(if self.below { "" } else { "Nothing selected" });
        };
        let shown = self.strip.visible();
        let tabs = shown.iter().map(|slot| TabView {
            key: slot.key.clone().into(),
            title: slot.of.tab.title.clone().into(),
            icon: slot
                .of
                .tab
                .icon
                .clone()
                .or_else(|| crate::choice::sign("\u{f06e}")),
            state: self.tab_state(slot, cx),
            tip: None,
        });
        // The "+" page is no tab, so none is selected while it shows.
        let at = match self.offers {
            Some(_) => usize::MAX,
            None => self.strip.at(),
        };
        let pick = cx.listener(|this: &mut Self, at: &usize, _, cx| {
            cx.emit(PreviewEvent::Focus);
            this.pick(*at, cx);
        });
        let keys = self.shown();
        let menu = cx.listener(move |this: &mut Self, (at, place): &(usize, _), _, cx| {
            if let Some(key) = keys.get(*at) {
                cx.emit(PreviewEvent::Menu(this.tab_spot(key), *place));
            }
        });
        let id = if self.below { "tabs-below" } else { "tabs" };
        let strip = TabStrip::new(id, tabs.collect(), at, move |at, window, cx| {
            pick(&at, window, cx);
        })
        .on_menu(move |at, place, window, cx| menu(&(at, place), window, cx))
        .numbers(self.first)
        .track_scroll(&self.tabs_scroll);
        // With both rows in one, a place in it says nothing about the other.
        let strip = if self.whole || self.pinned.is_some() {
            strip
        } else {
            let begin = cx.weak_entity();
            let end = cx.listener(|this: &mut Self, (key, on): &(SharedString, Drop), _, cx| {
                this.dropped(key, *on, cx);
            });
            strip.on_move(
                move |_, cx| {
                    let _ = begin.update(cx, |this, cx| {
                        this.dragging = true;
                        cx.notify();
                    });
                },
                move |drag, on, window, cx| end(&(drag.key.clone(), on), window, cx),
            )
        };
        if self.below && self.pinned.is_some() {
            return row
                .child(item_icon(item, None, ui))
                .child(
                    div()
                        .flex_shrink(1.)
                        .min_w(rems(3.))
                        .truncate()
                        .font_weight(ui.palette.strong())
                        .child(item.name.clone()),
                )
                .child(div().flex_1().min_w_0().child(strip))
                .child(
                    Button::of(Command::Pin, Kind::Tool)
                        .title("Let it go")
                        .on(true),
                );
        }
        // What is about the item stands in the upper row.
        if self.below {
            return row.child(div().flex_1().min_w_0().child(strip));
        }
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(|_, event: &MouseDownEvent, _, cx| {
                cx.emit(PreviewEvent::Menu(Spot::Item, event.position));
            }),
        )
        .child(item_icon(item, None, ui))
        .child(
            div()
                .flex_shrink(1.)
                .min_w(rems(3.))
                .truncate()
                .text_size(rems(ui.size.text + 0.1))
                .font_weight(ui.palette.strong())
                .child(item.name.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(rems(0.2))
                .child(div().min_w_0().child(strip))
                .child(Button::of(Command::AddPreview, Kind::Tool).on(self.offers.is_some())),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .child(Button::of(Command::CopyPath, Kind::Tool))
                .when(item.url.is_some(), |tools| {
                    tools.child(Button::of(Command::OpenPage, Kind::Tool))
                })
                .child(Button::of(Command::Actions, Kind::Tool))
                .when(!self.whole, |tools| {
                    tools.child(Button::of(Command::Pin, Kind::Tool))
                })
                .child(Button::of(Command::WidePreview, Kind::Tool)),
        )
    }

    /// A tab was dropped here, from this row or from the other one.
    pub fn dropped(&mut self, key: &str, on: Drop, cx: &mut Context<Self>) {
        let shown = self.shown();
        let to = match on {
            Drop::Before(at) => shown.get(at).cloned().map(To::Before),
            Drop::After(at) => shown.get(at).cloned().map(To::After),
            Drop::End => Some(To::Last { below: self.below }),
        };
        // On itself, nothing happens.
        let itself = matches!(&to, Some(To::Before(on) | To::After(on)) if on == key);
        if let Some(to) = to.filter(|_| !itself) {
            self.shift_tab(key, &to, true, cx);
        }
    }

    fn body(&mut self, ui: &Ui, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(page) = self.offers_view(ui, cx) {
            return page;
        }
        if let Some(site) = self.site_view(ui, window, cx) {
            return self.beside_site(site, ui, window, cx);
        }
        let draw = cx.processor(|this, at: usize, window, cx| this.piece(at, window, cx));
        div()
            .id("preview-body")
            .relative()
            .size_full()
            .on_scroll(cx.listener(|this, _, _, _| this.strip.touched = true))
            .child(
                list(self.list.clone(), draw)
                    .size_full()
                    .py(rems(ui.size.pane + 0.1)),
            )
            .vertical_scrollbar(&self.list)
            .into_any_element()
    }

    /// Rows that come with a website stand above it, such as other servers.
    fn beside_site(
        &mut self,
        site: AnyElement,
        ui: &Ui,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let above = (1..self.pieces.len().min(8))
            .map(|at| self.piece(at, window, cx))
            .collect::<Vec<_>>();
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(!above.is_empty(), |body| {
                body.child(
                    div()
                        .flex_none()
                        .py(rems(ui.size.pane * 0.5))
                        .children(above),
                )
            })
            .child(div().flex_1().min_h_0().child(site))
            .into_any_element()
    }

    fn piece(&mut self, at: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = Ui::get(cx).clone();
        let ui = &ui;
        let pieces = Rc::clone(&self.pieces);
        let Some(piece) = pieces.get(at) else {
            return div().into_any_element();
        };
        let palette = &ui.palette;
        let block = || {
            div()
                .w_full()
                .px(rems(ui.size.pane + 0.3))
                .pb(rems(0.7))
                .text_size(rems(ui.size.text))
        };
        match piece {
            Piece::Place => match self.item.as_ref().filter(|_| !self.below) {
                Some(item) => block().child(self.place(item, ui)).into_any_element(),
                None => div().into_any_element(),
            },
            Piece::Problem(problem) => {
                let this = cx.weak_entity();
                let again = move |_: &mut Window, cx: &mut gpui::App| {
                    // The pane goes only with its window.
                    let _ = this.update(cx, |this, cx| this.reload(cx));
                };
                let card = problem_card(problem, self.item.as_ref(), Some(Box::new(again)), ui);
                block().child(card).into_any_element()
            }
            Piece::Loading => block().child(spinner("loading", cx)).into_any_element(),
            // The keyboard goes to the preview, and that loads it.
            Piece::Look => block()
                .flex()
                .items_center()
                .gap(rems(0.7))
                .text_color(palette.muted)
                .child(
                    match self.below {
                        // The key goes to the upper row.
                        true => Button::new("look", "Look", Kind::Primary),
                        false => Button::of(Command::FocusPreview, Kind::Primary).label("Look"),
                    }
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Focus))),
                )
                .child("This preview waits until you look at it")
                .into_any_element(),
            Piece::Title(text) => block()
                .text_size(rems(1.3))
                .font_weight(palette.strong())
                .child(text.clone())
                .into_any_element(),
            Piece::Note(text) => block()
                .text_color(palette.muted)
                .child(div().max_w(rems(COLUMN)).child(text.clone()))
                .into_any_element(),
            Piece::Facts(facts) => block().child(facts_row(facts, ui)).into_any_element(),
            Piece::Markdown {
                text,
                base,
                pictures,
            } => block()
                .child(self.markdown(at, text, (base.as_deref(), pictures.as_deref()), ui, cx))
                .into_any_element(),
            Piece::Line { spans, first, last } => line(spans, *first, *last, ui),
            Piece::Heading(text) => block()
                .pt(rems(0.3))
                .pb(rems(0.25))
                .font_weight(palette.strong())
                .child(text.clone())
                .into_any_element(),
            Piece::Row(entry) => wide(self.link_row(at, entry, ui, cx), ui),
            Piece::Node(branch) => wide(self.branch(at, branch, ui, cx), ui),
            Piece::Gap => div().h(rems(0.8)).into_any_element(),
            Piece::Image(own) => block().child(image(own, ui)).into_any_element(),
        }
    }

    /// Where it is, and what the user said about it.
    fn place(&self, item: &Item, ui: &Ui) -> Div {
        let path = item.path.as_deref().or(item.url.as_deref());
        let catalog = self.host.catalog();
        let note = catalog.get(&item.id).and_then(|entry| entry.note.clone());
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
                    .child(
                        div()
                            .flex()
                            .child(Button::of(Command::EditTags, Kind::Tool))
                            .child(Button::of(Command::EditNote, Kind::Tool)),
                    ),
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

    fn markdown(
        &self,
        at: usize,
        text: &SharedString,
        (base, shows): (Option<&str>, Option<&str>),
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> Div {
        let palette = &ui.palette;
        let (base, page) = (
            base.map(str::to_string),
            self.item.as_ref().and_then(|item| item.url.clone()),
        );
        let this = cx.weak_entity();
        let (folder, shows) = (base.clone(), shows.map(str::to_string));
        let pictures = Arc::clone(&ui.pictures);
        let wide = (COLUMN * ui.rem * 2.) as u32;
        // Another text must not start with the state of this one.
        let id = format!("text-{}-{at}", self.from.as_deref().unwrap_or_default());
        let view = TextView::markdown(SharedString::from(id), text.clone())
            .selectable(true)
            .inline_code_style(
                StyleRefinement::default()
                    .bg(palette.raised)
                    .text_color(palette.ink),
            )
            .image_source(move |address| {
                let address = pieces::picture(address, folder.as_deref());
                match pictures.get(Subject::InText(&address, shows.as_deref()), wide) {
                    Some(picture) => ImageSource::Render(picture.image),
                    // It is on its way, or its server has no business here.
                    None => ImageSource::Custom(Arc::new(|_, _| None)),
                }
            })
            .on_link_click(move |link, _, _, cx| {
                if let Some(url) = pieces::target(link, base.as_deref(), page.as_deref()) {
                    let _ = this.update(cx, |_, cx| cx.emit(PreviewEvent::Url(url)));
                }
            });
        div().max_w(rems(COLUMN)).child(view)
    }

    fn link_row(&self, at: usize, entry: &Row, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = &ui.palette;
        let selected = self.cursor == Some(at);
        let bright = selected && self.focused;
        let quiet = match bright {
            true => palette.select_ink.opacity(0.85),
            false => palette.muted,
        };
        let ink = match bright {
            true => palette.select_ink,
            false => palette.tone(entry.tone),
        };
        // What a click does, before it does it.
        let goes = entry.to.as_ref().map(|to| match to {
            Link::Item(_) => "\u{f061}",
            Link::Url(_) => "\u{f08e}",
            Link::Action(_) => "\u{f0e7}",
        });
        let view = self
            .with_menu(
                at,
                frame(("link", at), goes.is_some(), selected, self.focused, ui),
                cx,
            )
            .w_full()
            .rounded(palette.corner())
            .group("link")
            .children(entry.icon.as_ref().map(|own| {
                let color = if bright {
                    quiet
                } else {
                    palette.tone(tone_of(entry))
                };
                icon(own, &entry.text, ui).text_color(color)
            }))
            .child(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .truncate()
                    .text_color(ink)
                    .child(entry.text.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(rems(3.))
                    .truncate()
                    .text_right()
                    .text_size(rems(ui.size.small))
                    .text_color(quiet)
                    .children(entry.about.clone()),
            );
        match goes {
            Some(sign) => view
                .child(
                    glyph(sign, ui)
                        .text_size(rems(ui.size.icon * 0.8))
                        .text_color(quiet)
                        .when(!selected, |sign| {
                            sign.invisible().group_hover("link", Styled::visible)
                        }),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.follow(at, cx)))
                .into_any_element(),
            None => view.into_any_element(),
        }
    }

    fn with_menu(&self, at: usize, row: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        row.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if let Some(spot) = this.spot_at(at) {
                    cx.emit(PreviewEvent::Menu(spot, event.position));
                }
            }),
        )
    }

    fn branch(&self, at: usize, branch: &Branch, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = &ui.palette;
        let selected = self.cursor == Some(at);
        let bright = selected && self.focused;
        let quiet = if bright {
            palette.select_ink
        } else {
            palette.muted
        };
        let sign = match (branch.folder, branch.open) {
            (true, Some(true)) => glyph("\u{f07c}", ui).text_color(quiet),
            (true, _) => glyph("\u{f07b}", ui).text_color(quiet),
            (false, _) => {
                let known = ending(&branch.name).and_then(|lang| language(lang, palette));
                match known {
                    Some((sign, color)) => {
                        glyph(sign, ui).text_color(if bright { quiet } else { color })
                    }
                    None => glyph("\u{f15b}", ui).text_color(quiet),
                }
            }
        };
        let fold = match branch.open {
            Some(true) => "\u{f107}",
            Some(false) => "\u{f105}",
            None => "",
        };
        let folds = branch.open.is_some();
        let view = self
            .with_menu(
                at,
                frame(("branch", at), folds, selected, self.focused, ui),
                cx,
            )
            .w_full()
            .h(rems(ui.size.row * 0.86))
            .rounded(palette.corner())
            .font_family(MONO)
            .text_size(rems(ui.size.small + 0.06))
            .child(
                div()
                    .flex_none()
                    .w(rems(branch.depth as f32 * ui.size.indent)),
            )
            .child(glyph(fold, ui).text_color(quiet))
            .child(sign)
            .child(div().min_w_0().truncate().child(branch.name.clone()));
        if folds {
            view.on_click(cx.listener(move |this, _, _, cx| this.follow(at, cx)))
                .into_any_element()
        } else {
            view.into_any_element()
        }
    }
}

/// The text of a row stands below the other text, and its plate goes a little
/// further out.
fn wide(row: AnyElement, ui: &Ui) -> AnyElement {
    div()
        .w_full()
        .px(rems(ui.size.pane + 0.3 - ui.size.side))
        .child(row)
        .into_any_element()
}

/// A row that leads nowhere looks the same, but does not answer the pointer.
fn frame(
    id: (&'static str, usize),
    leads: bool,
    selected: bool,
    strong: bool,
    ui: &Ui,
) -> Stateful<Div> {
    if leads {
        return row(id, selected, strong, ui);
    }
    div()
        .id(id)
        .flex_none()
        .h(rems(ui.size.row))
        .flex()
        .items_center()
        .gap(rems(ui.size.gap))
        .px(rems(ui.size.side))
        .text_size(rems(ui.size.text))
}

/// The tone of a row is about its state, which its icon shows best.
fn tone_of(entry: &Row) -> Tone {
    match entry.tone {
        Tone::Plain => Tone::Quiet,
        tone => tone,
    }
}

/// The language that the name of a file gives away.
fn ending(name: &str) -> Option<&'static str> {
    if name.eq_ignore_ascii_case("dockerfile") {
        return Some("dockerfile");
    }
    Some(
        match name.rsplit_once('.')?.1.to_ascii_lowercase().as_str() {
            "rs" => "rust",
            "ts" | "tsx" | "mts" => "typescript",
            "js" | "jsx" | "mjs" | "cjs" => "javascript",
            "go" => "go",
            "py" => "python",
            "swift" => "swift",
            "md" | "mdx" => "markdown",
            "sh" | "bash" | "zsh" => "shell",
            "java" => "java",
            "kt" => "kotlin",
            "rb" => "ruby",
            "c" | "h" => "c",
            "cpp" | "cc" | "hpp" => "c++",
            "cs" => "c#",
            "html" => "html",
            "css" | "scss" => "css",
            "php" => "php",
            "lua" => "lua",
            "nix" => "nix",
            "zig" => "zig",
            "vue" => "vue",
            "svelte" => "svelte",
            _ => return None,
        },
    )
}

fn facts_row(facts: &[Fact], ui: &Ui) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_x(rems(1.1))
        .gap_y(rems(0.3))
        .text_size(rems(ui.size.small + 0.04))
        .text_color(ui.palette.muted)
        .children(facts.iter().map(|fact| {
            div()
                .flex()
                .items_center()
                .gap(rems(0.3))
                .children(fact.icon.as_ref().map(|own| icon(own, &fact.text, ui)))
                .child(fact.text.clone())
        }))
}

/// One line of text in columns. Its block has a plate of its own.
fn line(spans: &[Span], first: bool, last: bool, ui: &Ui) -> AnyElement {
    let palette = &ui.palette;
    let mut text = String::new();
    let mut looks = Vec::new();
    for span in spans {
        let start = text.len();
        // gpui draws a tab as nothing.
        text.push_str(&span.text.replace('\t', "    "));
        let look = HighlightStyle {
            color: Some(palette.tone(span.tone)),
            font_weight: span.bold.then_some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        looks.push((start..text.len(), look));
    }
    if text.is_empty() {
        text.push(' ');
    }
    let corner = palette.corner();
    div()
        .w_full()
        .px(rems(ui.size.pane + 0.3))
        .when(last, |line| line.pb(rems(0.7)))
        .child(
            div()
                .w_full()
                .px(rems(0.6))
                .bg(palette.stripe.blend(palette.raised.opacity(0.5)))
                .when(first, |line| line.rounded_t(corner).pt(rems(0.35)))
                .when(last, |line| line.rounded_b(corner).pb(rems(0.35)))
                .font_family(MONO)
                .text_size(rems(ui.size.small + 0.02))
                .line_height(rems(ui.size.small + 0.5))
                .child(StyledText::new(text).with_highlights(looks)),
        )
        .into_any_element()
}

fn image(own: &Icon, ui: &Ui) -> Div {
    let side = 9.;
    let photo = match own {
        Icon::File(address) | Icon::Url(address) => Some(address),
        _ => None,
    };
    let wide = (COLUMN * ui.rem * 2.) as u32;
    if let Some(found) = photo.and_then(|at| ui.pictures.get(Subject::Photo(at), wide)) {
        // The file has two pixels for a point at most.
        let size = found.image.size(0);
        let scale = wide as f32 / COLUMN;
        let (width, height) = (size.width.0 as f32 / scale, size.height.0 as f32 / scale);
        return div().child(
            img(found.image)
                .w(rems(width))
                .h(rems(height))
                .rounded(ui.palette.corner()),
        );
    }
    match ui
        .pictures
        .get(Subject::Icon(own), (side * ui.rem * 2.) as u32)
    {
        Some(found) => div().child(img(found.image).size(rems(side))),
        None => match own {
            Icon::Glyph(sign) => div().child(
                glyph(sign.clone(), ui)
                    .w(rems(side * 0.6))
                    .text_size(rems(side * 0.5)),
            ),
            _ => div().text_color(ui.palette.muted).child("No picture yet"),
        },
    }
}

impl Render for PreviewPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        self.dragging &= cx.has_active_drag();
        let body = self.body(&ui, window, cx);
        if self.page().is_none() || !self.visible {
            self.sites.update(cx, |sites, _| sites.hide());
        }
        self.hand_over(window, cx);
        let header = self.header(&ui, cx);
        div()
            .id(if self.below {
                "preview-below"
            } else {
                "preview"
            })
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Focus)),
            )
            .child(Pane::new(
                if self.below {
                    "preview-pane-below"
                } else {
                    "preview-pane"
                },
                self.focused,
                header,
                body,
            ))
    }
}

impl PreviewPane {
    /// The keyboard goes from the pane to a page that appears, and back when
    /// it leaves. Nobody else loses it.
    fn hand_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A click into a page goes in, as Enter does.
        self.inside |= self.sites.read(cx).is_focused(window, cx);
        let wanted = gpui::Focusable::focus_handle(self, cx);
        let had = self.held.replace(wanted.clone());
        let moves = had.is_some_and(|had| had != wanted && had.is_focused(window));
        if moves {
            window.defer(cx, move |window, cx| window.focus(&wanted, cx));
        }
    }
}
