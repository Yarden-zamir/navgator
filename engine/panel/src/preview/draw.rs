//! Draws the pane and each piece of a document.

use super::{
    pieces::{self, Branch, Piece},
    rows::To,
    strip::{Phase, Slot},
    PreviewEvent, PreviewPane,
};
use crate::{
    components::{
        face, file_language, glyph, icon, item_icon, pane, problem_card, row, spinner, still_row,
        tag, tip, Button, Drop, Kind, TabDrag, TabMoves, TabState, TabStrip, TabView,
    },
    context::Spot,
    pictures::Subject,
    preview::live::State,
    theme::{Presses, Shapes},
    time::age,
    ui::Ui,
};
use gpui::{
    div, img, list, prelude::*, rems, AnyElement, App, Context, Div, FontWeight, HighlightStyle,
    ImageSource, MouseButton, Pixels, Point, SharedString, Stateful, StyleRefinement, StyledText,
    Window,
};
use gpui_component::{scroll::ScrollableElement as _, text::TextView};
use navgator_core::{
    command::Command,
    doc::{Fact, Link, Row, Span, Tone},
    item::{Icon, Item},
    problem::Problem,
};
use std::{rc::Rc, sync::Arc};

/// Longer lines are hard to read.
const COLUMN: f32 = 52.;

impl PreviewPane {
    pub(super) fn tab_state(&self, slot: &Slot, cx: &App) -> TabState {
        if matches!(slot.phase, Phase::Failed(_)) {
            return TabState::Failed;
        }
        let site = slot.site().filter(|_| slot.fresh);
        match site.and_then(|site| self.sites.read(cx).state(&site.url)) {
            Some(State::Loading) => return TabState::Loading,
            Some(State::Failed(_)) => return TabState::Failed,
            _ => {}
        }
        match &slot.phase {
            // An older state is on the screen, so nobody waits.
            Phase::Loading(_) if slot.doc.is_none() => TabState::Loading,
            _ if slot.news => TabState::News,
            _ => TabState::Ready,
        }
    }

    fn tab_strip(&self, cx: &Context<Self>) -> TabStrip {
        let tabs = self.strip.visible().into_iter().map(|slot| TabView {
            key: slot.key.clone().into(),
            title: slot.of.tab.title.clone().into(),
            icon: slot.of.tab.icon.clone().or_else(|| Icon::glyph("\u{f06e}")),
            state: self.tab_state(slot, cx),
        });
        let keys = self.shown();
        let moves = TabMoves {
            begin: Rc::new(cx.listener(|this, _: &TabDrag, _, cx| {
                this.dragging = true;
                cx.notify();
            })),
            end: Rc::new(cx.listener(|this, (key, on): &(SharedString, Drop), _, cx| {
                this.dropped(key, *on, cx);
            })),
        };
        TabStrip {
            id: if self.below { "tabs-below" } else { "tabs" }.into(),
            tabs: tabs.collect(),
            // The "+" page is no tab, so none is selected while it shows.
            active: self.offers.is_none().then(|| self.strip.at()),
            first: self.first,
            scroll: self.tabs_scroll.clone(),
            pick: Rc::new(cx.listener(|this, at: &usize, _, cx| {
                cx.emit(PreviewEvent::Focus);
                this.pick(*at, cx);
            })),
            menu: Rc::new(cx.listener(move |this, (at, place): &(usize, Point<Pixels>), _, cx| {
                if let Some(key) = keys.get(*at) {
                    cx.emit(PreviewEvent::Menu(this.tab_spot(key), *place));
                }
            })),
            // With both rows in one, a place in it says nothing about the other.
            moves: (!self.whole && self.pinned.is_none()).then_some(moves),
        }
    }

    fn header(&self, ui: &Ui, cx: &Context<Self>) -> Div {
        let row = div().size_full().px(rems(ui.size.pane)).across(0.6);
        let Some(item) = &self.item else {
            return row.child(if self.below { "" } else { "Nothing selected" });
        };
        let strip = self.tab_strip(cx);
        let name = div()
            .flex_shrink(1.)
            .min_w(rems(3.))
            .truncate()
            .font_weight(ui.palette.strong())
            .child(item.name.clone());
        let tool = |command: Command| Button::of(command, Kind::Tool);
        if self.below && self.pinned.is_some() {
            return row
                .child(item_icon(item, &self.host.kind(&item.kind), None, ui))
                .child(name)
                .child(div().rest().child(strip))
                .child(tool(Command::Pin).title("Let it go").on(true));
        }
        // What is about the item stands in the upper row.
        if self.below {
            return row.child(div().rest().child(strip));
        }
        let tabs = div()
            .rest()
            .across(0.2)
            .child(div().min_w_0().child(strip))
            .child(tool(Command::AddPreview).on(self.offers.is_some()));
        let tools = div()
            .flex_none()
            .flex()
            .items_center()
            .child(tool(Command::CopyPath))
            .children(item.url.is_some().then(|| tool(Command::OpenPage)))
            .child(tool(Command::Actions))
            .children((!self.whole).then(|| tool(Command::Pin)))
            .child(tool(Command::WidePreview));
        row.on_right(cx.listener(|_, place, _, cx| {
            cx.emit(PreviewEvent::Menu(Spot::Item, *place));
        }))
        .child(item_icon(item, &self.host.kind(&item.kind), None, ui))
        .child(name.text_size(rems(ui.size.text + 0.1)))
        .child(tabs)
        .child(tools)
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
            return self.beside_site(site, ui, cx);
        }
        let draw = cx.processor(|this, at: usize, _, cx| this.piece(at, cx));
        div()
            .id("preview-body")
            .relative()
            .size_full()
            .on_scroll(cx.listener(|this, _, _, _| this.strip.touched = true))
            .child(list(self.list.clone(), draw).size_full().py(rems(ui.size.pane + 0.1)))
            .vertical_scrollbar(&self.list)
            .into_any_element()
    }

    /// Rows that come with a website stand above it, such as other servers.
    fn beside_site(&self, site: AnyElement, ui: &Ui, cx: &Context<Self>) -> AnyElement {
        let above = (1..self.pieces.len().min(8)).map(|at| self.piece(at, cx));
        let above = above.collect::<Vec<_>>();
        let rows = div().flex_none().py(rems(ui.size.pane * 0.5));
        div()
            .size_full()
            .flex()
            .flex_col()
            .children((!above.is_empty()).then(|| rows.children(above)))
            .child(div().flex_1().min_h_0().child(site))
            .into_any_element()
    }

    fn piece(&self, at: usize, cx: &Context<Self>) -> AnyElement {
        let ui = Ui::get(cx);
        let palette = &ui.palette;
        let Some(piece) = self.pieces.get(at) else {
            return div().into_any_element();
        };
        let block =
            div().w_full().px(rems(ui.size.pane + 0.3)).pb(rems(0.7)).text_size(rems(ui.size.text));
        let view = match piece {
            Piece::Place => match self.item.as_ref().filter(|_| !self.below) {
                Some(item) => block.child(self.place(item, ui)),
                None => div(),
            },
            Piece::Problem(problem) => block.child(self.problem(problem, ui, cx)),
            Piece::Loading => block.child(spinner("loading", cx)),
            // The keyboard goes to the preview, and that loads it.
            Piece::Look => {
                let look = match self.below {
                    // The key goes to the upper row.
                    true => Button::new("look", "Look", Kind::Primary),
                    false => Button::of(Command::FocusPreview, Kind::Primary).label("Look"),
                };
                let look = look.on_click(cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Focus)));
                block
                    .across(0.7)
                    .text_color(palette.muted)
                    .child(look)
                    .child("This preview waits until you look at it")
            }
            Piece::Title(text) => {
                block.text_size(rems(1.3)).font_weight(palette.strong()).child(text.clone())
            }
            Piece::Note(text) => {
                block.text_color(palette.muted).child(div().max_w(rems(COLUMN)).child(text.clone()))
            }
            Piece::Facts(facts) => block.child(facts_row(facts, ui)),
            Piece::Markdown { text, base, pictures } => {
                block.child(self.markdown(at, text, base.clone(), pictures.clone(), ui, cx))
            }
            Piece::Line { spans, first, last } => line(spans, *first, *last, ui),
            Piece::Heading(text) => {
                block.pt(rems(0.3)).pb(rems(0.25)).font_weight(palette.strong()).child(text.clone())
            }
            Piece::Row(entry) => wide(ui).child(self.link_row(at, entry, ui, cx)),
            Piece::Item(item) => wide(ui).child(self.item_row(at, item, ui, cx)),
            Piece::Node(branch) => wide(ui).child(self.branch(at, branch, ui, cx)),
            Piece::Gap => div().h(rems(0.8)),
            Piece::Image(own) => block.child(image(own, ui)),
        };
        view.into_any_element()
    }

    /// With a button that loads the preview once more.
    pub(super) fn problem(&self, problem: &Problem, ui: &Ui, cx: &Context<Self>) -> Div {
        let this = cx.weak_entity();
        let again = move |_: &mut Window, cx: &mut App| {
            // The pane goes only with its window.
            let _ = this.update(cx, |this, cx| this.reload(cx));
        };
        problem_card(problem, self.item.as_ref(), Some(Box::new(again)), None, ui)
    }

    /// Where it is, and what the user said about it.
    fn place(&self, item: &Item, ui: &Ui) -> Div {
        let path = item.path.as_deref().or(item.url.as_deref());
        let catalog = self.host.catalog();
        let note = catalog.get(&item.id).and_then(|entry| entry.note.clone());
        let about = div()
            .across(0.4)
            .flex_wrap()
            .children(path.map(|path| {
                div().code().quiet(ui).pr(rems(0.4)).child(self.host.world().show_path(path))
            }))
            .children(item.tags.iter().map(|name| tag(name, false, ui)))
            .child(
                div()
                    .flex()
                    .child(Button::of(Command::EditTags, Kind::Tool))
                    .child(Button::of(Command::EditNote, Kind::Tool)),
            );
        div().down(0.35).child(about).children(note.map(|note| {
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
        base: Option<String>,
        shows: Option<String>,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> Div {
        let palette = &ui.palette;
        let page = self.item.as_ref().and_then(|item| item.url.clone());
        let this = cx.weak_entity();
        let folder = base.clone();
        let pictures = Arc::clone(&ui.pictures);
        let wide = (COLUMN * ui.rem * 2.) as u32;
        // Another text must not start with the state of this one.
        let id = format!("text-{}-{at}", self.from.as_deref().unwrap_or_default());
        let view = TextView::markdown(SharedString::from(id), text.clone())
            .selectable(true)
            .inline_code_style(
                StyleRefinement::default().bg(palette.raised).text_color(palette.ink),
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

    /// A row of the preview, whether it leads somewhere or not.
    fn frame(
        &self,
        id: &'static str,
        at: usize,
        leads: bool,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let row = match leads {
            true => row((id, at), self.cursor == Some(at), self.focused, ui)
                .on_click(cx.listener(move |this, _, _, cx| this.follow(at, cx))),
            false => still_row((id, at), ui).w_full(),
        };
        row.rounded(ui.palette.corner()).on_right(cx.listener(move |this, place, _, cx| {
            if let Some(spot) = this.spot_at(at) {
                cx.emit(PreviewEvent::Menu(spot, *place));
            }
        }))
    }

    fn link_row(&self, at: usize, entry: &Row, ui: &Ui, cx: &Context<Self>) -> Stateful<Div> {
        let palette = &ui.palette;
        let selected = self.cursor == Some(at);
        let bright = selected && self.focused;
        let quiet = palette.quiet(bright);
        let ink = if bright { palette.select_ink } else { palette.tone(entry.tone) };
        // What a click does, before it does it.
        let goes = entry.to.as_ref().map(|to| match to {
            Link::Item(_) => "\u{f061}",
            Link::Url(_) => "\u{f08e}",
            Link::Action(_) => "\u{f0e7}",
        });
        self.frame("link", at, goes.is_some(), ui, cx)
            .group("link")
            .children(entry.icon.as_ref().map(|own| {
                let color = if bright { quiet } else { palette.tone(tone_of(entry)) };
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
                    .small(ui)
                    .text_color(quiet)
                    .children(entry.about.clone()),
            )
            .children(goes.map(|sign| {
                let sign = glyph(sign, ui).text_size(rems(ui.size.icon * 0.8)).text_color(quiet);
                sign.when(!selected, |sign| sign.invisible().group_hover("link", Styled::visible))
            }))
    }

    /// The same line as in the list, in short.
    fn item_row(&self, at: usize, item: &Item, ui: &Ui, cx: &Context<Self>) -> Stateful<Div> {
        let palette = &ui.palette;
        let bright = self.cursor == Some(at) && self.focused;
        let quiet = palette.quiet(bright);
        let ground = if bright { palette.select } else { palette.surface };
        let small = || div().flex_none().small(ui).text_color(quiet);
        let state = item.state.as_ref().filter(|state| !state.text.is_empty()).map(|state| {
            let ink = if bright { palette.select_ink } else { palette.tone(state.tone) };
            small().text_color(ink).child(state.text.clone())
        });
        let time = item.recent().map(|then| age(self.host.world().now(), then));
        let row = row(("item", at), self.cursor == Some(at), self.focused, ui);
        row.rounded(palette.corner())
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                cx.emit(PreviewEvent::Focus);
                this.cursor = Some(at);
                cx.emit(PreviewEvent::Selected);
                if event.click_count() == 2 {
                    cx.emit(PreviewEvent::Open);
                }
                cx.notify();
            }))
            .on_right(cx.listener(move |this, place: &Point<Pixels>, _, cx| {
                cx.emit(PreviewEvent::Focus);
                this.cursor = Some(at);
                cx.emit(PreviewEvent::Selected);
                cx.emit(PreviewEvent::Menu(Spot::Item, *place));
            }))
            .child(face(item, &self.host.kind(&item.kind), bright.then_some(quiet), ground, ui))
            .children(item.prefix.clone().map(|prefix| small().child(prefix.trim().to_string())))
            .child(div().min_w_0().flex_shrink(1.).truncate().child(item.name.clone()))
            .child(div().flex_1())
            .children(state)
            .children(item.fact("author").map(|author| small().child(author.to_string())))
            .children(time.map(|time| small().code().w(rems(2.2)).text_right().child(time)))
    }

    fn branch(&self, at: usize, branch: &Branch, ui: &Ui, cx: &Context<Self>) -> Stateful<Div> {
        let palette = &ui.palette;
        let bright = self.cursor == Some(at) && self.focused;
        let quiet = if bright { palette.select_ink } else { palette.muted };
        let (sign, color) = match (branch.folder, branch.open) {
            (true, Some(true)) => ("\u{f07c}", quiet),
            (true, _) => ("\u{f07b}", quiet),
            (false, _) => file_language(&branch.name, ui).unwrap_or(("\u{f15b}", quiet)),
        };
        let fold = match branch.open {
            Some(true) => "\u{f107}",
            Some(false) => "\u{f105}",
            None => "",
        };
        self.frame("branch", at, branch.open.is_some(), ui, cx)
            .h(rems(ui.size.row * 0.86))
            .code()
            .text_size(rems(ui.size.small + 0.06))
            .child(div().flex_none().w(rems(branch.depth as f32 * ui.size.indent)))
            .child(glyph(fold, ui).text_color(quiet))
            .child(glyph(sign, ui).text_color(if bright { quiet } else { color }))
            .child(div().min_w_0().truncate().child(branch.name.clone()))
    }
}

/// The text of a row stands below the other text, and its plate goes a little
/// further out.
fn wide(ui: &Ui) -> Div {
    div().w_full().px(rems(ui.size.pane + 0.3 - ui.size.side))
}

/// The tone of a row is about its state, which its icon shows best.
fn tone_of(entry: &Row) -> Tone {
    match entry.tone {
        Tone::Plain => Tone::Quiet,
        tone => tone,
    }
}

fn facts_row(facts: &[Fact], ui: &Ui) -> Div {
    let one = |fact: &Fact| {
        let icon = fact.icon.as_ref().map(|own| icon(own, &fact.text, ui));
        div().across(0.3).children(icon).child(fact.text.clone())
    };
    div()
        .flex()
        .flex_wrap()
        .gap_x(rems(1.1))
        .gap_y(rems(0.3))
        .text_size(rems(ui.size.small + 0.04))
        .text_color(ui.palette.muted)
        .children(facts.iter().map(one))
}

/// One line of text in columns. Its block has a plate of its own.
fn line(spans: &[Span], first: bool, last: bool, ui: &Ui) -> Div {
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
    let plate = div()
        .w_full()
        .px(rems(0.6))
        .bg(palette.stripe.blend(palette.raised.opacity(0.5)))
        .when(first, |plate| plate.rounded_t(corner).pt(rems(0.35)))
        .when(last, |plate| plate.rounded_b(corner).pb(rems(0.35)))
        .code()
        .text_size(rems(ui.size.small + 0.02))
        .line_height(rems(ui.size.small + 0.5))
        .child(StyledText::new(text).with_highlights(looks));
    div().w_full().px(rems(ui.size.pane + 0.3)).when(last, |line| line.pb(rems(0.7))).child(plate)
}

fn image(own: &Icon, ui: &Ui) -> Div {
    const SIDE: f32 = 9.;
    let wide = (COLUMN * ui.rem * 2.) as u32;
    if let Icon::File(address) | Icon::Url(address) = own {
        if let Some(found) = ui.pictures.get(Subject::Photo(address), wide) {
            // The file has two pixels for a point at most.
            let size = found.image.size(0);
            let side = |pixels: gpui::DevicePixels| rems(pixels.0 as f32 * COLUMN / wide as f32);
            let photo = img(found.image).w(side(size.width)).h(side(size.height));
            return div().child(photo.rounded(ui.palette.corner()));
        }
    }
    let found = ui.pictures.get(Subject::Icon(own), (SIDE * ui.rem * 2.) as u32);
    match (found, own) {
        (Some(found), _) => div().child(img(found.image).size(rems(SIDE))),
        (None, Icon::Glyph(sign)) => {
            let sign = glyph(sign.clone(), ui).w(rems(SIDE * 0.6)).text_size(rems(SIDE * 0.5));
            div().child(sign)
        }
        _ => div().text_color(ui.palette.muted).child("No picture yet"),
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
            .id(if self.below { "preview-below" } else { "preview" })
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PreviewEvent::Focus)),
            )
            .child(pane(
                if self.below { "preview-pane-below" } else { "preview-pane" },
                self.focused,
                header,
                body,
                &ui,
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
