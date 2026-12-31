//! Draw the left pane.

use super::{EditKind, Line, ListEvent, ListPane};
use crate::{
    components::{
        calls, face, glyph, icon, keycap, row, spinner, tag, tip, Button, Kind, Pane, Sight,
    },
    context::Spot,
    setting,
    theme::{hue_of, Presses, Shapes},
    time::age,
    ui::Ui,
};
use gpui::{
    deferred, div, hsla, prelude::*, px, rems, uniform_list, AnyElement, ClickEvent, Context, Div,
    FontWeight, HighlightStyle, Hsla, MouseButton, Pixels, Point, Stateful, StyledText, Window,
};
use navgator_core::{
    catalog::Entry,
    command::Command,
    config::Sort,
    item::{kind, Item},
    list::{ItemRow, Row},
    plugin::Kind as KindOf,
};
use std::ops::Range;

/// `fix(tide): the moon` is about the moon. The start says how it was written.
fn subject(title: &str) -> &str {
    let Some((start, rest)) = title.split_once(": ") else { return title };
    let word = start.trim_end_matches('!').split('(').next().unwrap_or_default();
    let usual =
        ["feat", "fix", "docs", "test", "chore", "refactor", "perf", "ci", "build", "style"];
    if usual.contains(&word) && !rest.is_empty() {
        rest
    } else {
        title
    }
}

impl Render for ListPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let sight = self.sight(cx);
        self.eyes.update(cx, |eyes, cx| eyes.see(sight, cx));
        let header = self.header(&ui, cx);
        let popover = self
            .search
            .update(cx, |search, cx| search.popover(cx))
            .map(|options| deferred(div().absolute().top(px(2.)).left(rems(3.4)).child(options)));
        let rows = div().relative().flex_1().min_h_0().child(self.body(&ui, cx));
        let body = div()
            .size_full()
            .flex()
            .flex_col()
            .children(self.crumbs(&ui, cx))
            .child(rows)
            .children(self.told(&ui))
            .children(popover);
        div()
            .id("list")
            .size_full()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ListEvent::Focus)))
            .on_right(cx.listener(|_, place, _, cx| {
                cx.emit(ListEvent::Menu(Spot::List, *place));
            }))
            .child(Pane::new("list-pane", self.focused, header, body))
    }
}

impl ListPane {
    /// The eyes go along with the selection. When another pane has the keyboard,
    /// they look there.
    fn sight(&self, cx: &Context<Self>) -> Sight {
        let last = self.lines.len().saturating_sub(1).max(1);
        let along = self.at as f32 / last as f32;
        let text = self.search.read(cx).text();
        Sight {
            at: if self.focused { (0., 2. * along - 1.) } else { (1., 0.) },
            lost: self.lines.is_empty() && !text.is_empty() && !self.beyond,
            busy: self.busy,
            text,
        }
    }

    fn header(&self, ui: &Ui, cx: &Context<Self>) -> Div {
        let palette = ui.palette;
        let several = self.chosen.len() > 1;
        let tools = div()
            .flex_none()
            .flex()
            .child(Button::of(Command::Sort, Kind::Tool).icon(setting::sort_icon(self.ask.sort)))
            .child(Button::of(Command::Group, Kind::Tool).on(self.ask.group))
            .child(Button::of(Command::Create, Kind::Tool));
        div()
            .size_full()
            .across(0.5)
            .pl(rems(ui.size.pane + 0.1))
            .pr(rems(ui.size.pane * 0.7))
            .child(self.eyes.clone())
            .child(div().rest().h_full().child(self.search.clone()))
            .children(self.beyond.then(|| spinner("beyond", cx)))
            .children(several.then(|| {
                div()
                    .flex_none()
                    .px(rems(0.4))
                    .rounded(palette.corner())
                    .bg(palette.accent)
                    .text_color(palette.accent_ink)
                    .small(ui)
                    .child(format!("{} selected", self.chosen.len()))
            }))
            .children((!several && !self.ask.text.is_empty()).then(|| {
                let count = format!("{}/{}", self.view.found, self.view.total);
                div().flex_none().code().quiet(ui).child(count)
            }))
            .child(tools)
    }

    fn body(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        if self.lines.is_empty() {
            return self.empty(ui, cx);
        }
        if let Some(edit) = self.edit.as_ref().filter(|e| e.opens_under_row()) {
            return self.body_with_inline_editor(edit, ui, cx);
        }
        uniform_list(
            "rows",
            self.lines.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let ui = Ui::get(cx).clone();
                range.map(|at| this.line(at, &ui, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full()
        .py(rems(0.3))
        .into_any_element()
    }

    /// Where the list is, when it is inside of something.
    fn crumbs(&self, ui: &Ui, cx: &Context<Self>) -> Option<Div> {
        self.ask.inside.as_ref()?;
        let palette = ui.palette;
        let ground = palette.surface;
        let parts = self.inside().map(|entry| {
            div()
                .across(0.3)
                .min_w_0()
                .child(face(&entry.item, &self.kind(&entry.item), None, ground, ui))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .bold()
                        .child(self.title(entry, &entry.children).to_string()),
                )
        });
        let mut all = Vec::new();
        for part in parts {
            if !all.is_empty() {
                all.push(div().flex_none().quiet(ui).child("\u{203a}"));
            }
            all.push(part);
        }
        let out = Button::of(Command::StepOut, Kind::Tool);
        Some(
            div()
                .flex_none()
                .h(rems(ui.size.row + 0.25))
                .px(rems(ui.size.side))
                .across(0.5)
                .border_b_1()
                .border_color(palette.hairline)
                .child(out.on_click(cx.listener(|_, _, window, cx| {
                    Ui::run(&Command::StepOut.into(), window, cx);
                })))
                .children(all),
        )
    }

    /// The selected line in words, so that nobody has to know the signs.
    fn told(&self, ui: &Ui) -> Option<Div> {
        let row = self.row_at(self.at).filter(|_| self.wanted.is_none())?;
        let entry = &self.catalog.entries[row.entry];
        let palette = ui.palette;
        let word = |text: String| div().flex_none().text_color(palette.ink).child(text);
        let holds = kind::only_holds(&entry.item.kind);
        let about = entry.item.about.clone().filter(|_| holds);
        let mut words = vec![word(about.unwrap_or_else(|| self.kind(&entry.item).name))];
        if self.title(entry, &row.parts) != entry.item.name {
            words.push(div().min_w_0().truncate().child(entry.item.name.clone()));
        }
        if let Some(state) = entry.item.state.as_ref().filter(|state| !state.text.is_empty()) {
            let text = state.text.clone();
            words.push(div().flex_none().text_color(palette.tone(state.tone)).child(text));
        }
        for part in &row.parts {
            let item = self.item_of(*part);
            let number = item.prefix.as_deref().map(str::trim).filter(|text| text.starts_with('#'));
            let name = [Some(self.kind(item).name.as_str()), number]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            words.push(div().flex_none().child("\u{b7}"));
            words.push(word(name));
            if let Some(state) = item.state.as_ref().filter(|state| !state.text.is_empty()) {
                let text = state.text.clone();
                words.push(div().flex_none().text_color(palette.tone(state.tone)).child(text));
            }
        }
        Some(
            div()
                .flex_none()
                .h(rems(ui.size.row))
                .px(rems(ui.size.side + 0.3))
                .across(0.4)
                .overflow_hidden()
                .border_t_1()
                .border_color(palette.hairline)
                .quiet(ui)
                .small(ui)
                .children(words),
        )
    }

    pub(super) fn kind(&self, item: &Item) -> KindOf {
        self.kinds.get(&item.kind).cloned().unwrap_or_default()
    }

    pub(super) fn is_copy(&self, at: usize) -> bool {
        !self.kind(self.item_of(at)).copies.is_empty()
    }

    /// What tells a copy apart, when its name does not.
    fn other_name<'a>(&self, item: &'a Item) -> Option<&'a str> {
        Some(self.kind(item).copies)
            .filter(|fact| !fact.is_empty())
            .and_then(|fact| item.other_name(&fact))
    }

    /// What a line is about: a worktree has the title of its pull request,
    /// unless the user gave it a name.
    pub fn title<'a>(&'a self, entry: &'a Entry, parts: &[usize]) -> &'a str {
        let own = entry.item.name.as_str();
        if entry.renamed || self.kind(&entry.item).copies.is_empty() {
            return own;
        }
        let titles = |item: &&Item| self.kinds.get(&item.kind).is_some_and(|kind| kind.titles);
        let found = parts.iter().map(|&at| self.item_of(at)).find(titles);
        found.map_or(own, |item| subject(&item.name))
    }

    /// The other sides of an item, on its line.
    fn parts(
        &self,
        at: usize,
        row: &ItemRow,
        strong: bool,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let palette = ui.palette;
        let ground = if strong { palette.select } else { palette.surface };
        let quiet = strong.then(|| palette.quiet(true));
        let wide = self.width > 34.;
        let one = |(index, part): (usize, &usize)| {
            let item = self.item_of(*part);
            let says = calls(item).filter(|_| wide).map(|state| {
                let ink = if strong { palette.select_ink } else { palette.tone(state.tone) };
                div().small(ui).whitespace_nowrap().text_color(ink).child(state.text.clone())
            });
            let state = item.state.as_ref().map(|state| state.text.as_str()).unwrap_or_default();
            let about = [self.kind(item).name.as_str(), &item.name, state].map(str::to_string);
            let about = about.into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>();
            let id = item.id.clone();
            div()
                .id(("part", at * 8 + index))
                .flex_none()
                .across(0.35)
                .cursor_pointer()
                .tooltip(tip(about.join("  \u{b7}  "), None))
                .child(face(item, &self.kind(item), quiet, ground, ui))
                .children(says)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.select(at, cx);
                    cx.emit(ListEvent::Part(id.clone()));
                }))
        };
        // What gives the line its title comes first.
        let mut parts = row.parts.iter().collect::<Vec<_>>();
        parts.sort_by_key(|part| !self.kind(self.item_of(**part)).titles);
        parts.into_iter().take(6).enumerate().map(one).collect()
    }

    /// Never a blank list: say why, and offer the ways on.
    fn empty(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let search = self.search.read(cx);
        let (text, commands) = (search.text(), search.command().is_some());
        let page =
            div().p(rems(ui.size.pane + 0.5)).down(0.6).items_start().text_color(ui.palette.muted);
        let wait = |id: &'static str, what: &'static str| {
            div().flex().gap(rems(0.5)).child(spinner(id, cx)).child(what)
        };
        let page = if self.beyond {
            page.child(wait("look-beyond", "Not in your lists. Asking the sources"))
        } else if text.is_empty() && self.ask.inside.is_some() {
            page.child("Nothing belongs to it now").child(Button::of(Command::StepOut, Kind::Plain))
        } else if text.is_empty() && self.busy {
            page.child(wait("first-look", "Looking for your things"))
        } else if text.is_empty() {
            page.child("Nothing here yet. Say in the settings where to look.")
                .child(Button::of(Command::Sources, Kind::Primary))
        } else {
            let without = search.chips.iter().cloned().enumerate().map(|(index, chip)| {
                Button::new(format!("drop-{index}"), format!("Without {chip}"), Kind::Plain)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.search.update(cx, |search, cx| search.toggle(&chip, cx));
                    }))
            });
            let make = Button::of(Command::Create, Kind::Plain).label("Make something new");
            page.child(format!("Nothing matches {text}"))
                .children(without)
                .children((!commands).then_some(make))
        };
        page.into_any_element()
    }

    pub(super) fn line(&self, at: usize, ui: &Ui, cx: &Context<Self>) -> AnyElement {
        // While an item is on its way, no other one is selected.
        let selected = at == self.at && self.waiting().is_none();
        let frame = row(("row", at), selected, self.focused, ui);
        let line = match (self.lines[at], self.row(at)) {
            (_, Some(Row::Item(row))) => self.item_row(at, row, frame, ui, cx),
            (_, Some(Row::More { hidden, depth, .. })) => self
                .clicks(at, frame, cx)
                .child(self.indent(*depth, ui))
                // Where the names of the others start.
                .child(div().flex_none().w(rems(0.75 + ui.size.gap + ui.size.icon * 1.2)))
                .child(div().small(ui).opacity(0.8).child(format!("Show {hidden} more"))),
            (_, Some(Row::Title(title))) => {
                return div()
                    .h(rems(ui.size.row))
                    .px(rems(ui.size.side + 0.3))
                    .flex()
                    .items_end()
                    .pb(rems(0.2))
                    .quiet(ui)
                    .bold()
                    .child(title.clone())
                    .into_any_element()
            }
            (Line::Choice(index), _) => self.choice_row(at, index, frame, ui, cx),
            _ => self
                .clicks(at, frame, cx)
                .when(!selected, |row| row.text_color(ui.palette.muted))
                .child(self.indent(0, ui))
                .child(glyph("\u{f067}", ui))
                .child(Command::Sources.title()),
        };
        line.into_any_element()
    }

    fn hover(&mut self, at: usize, on: bool, cx: &mut Context<Self>) {
        // The next row can say that it has the pointer before this one says
        // that it lost it.
        if on || self.hovered == Some(at) {
            self.hovered = on.then_some(at);
            cx.notify();
        }
    }

    /// One click selects, two open, the right button shows a menu.
    fn clicks(&self, at: usize, row: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        row.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            let Some(at) = this.leave_edit(at, window, cx) else {
                return;
            };
            cx.emit(ListEvent::Focus);
            let held = event.modifiers();
            if held.shift {
                return this.select_to(at, cx);
            }
            if held.platform {
                return this.select_too(at, cx);
            }
            this.select(at, cx);
            // One click is enough where there is nothing to look at.
            let single = this.row_at(at).is_none();
            // Between two clicks, news can put another item here.
            let here = this.id_at(at);
            let same = this.clicked == here;
            this.clicked = here;
            if event.click_count() == 2 && same || single {
                cx.emit(ListEvent::Open);
            }
        }))
        .on_right(cx.listener(move |this, place: &Point<Pixels>, window, cx| {
            let Some(at) = this.leave_edit(at, window, cx) else {
                return;
            };
            cx.emit(ListEvent::Focus);
            let item = this.row_at(at).is_some();
            // On one of several, the menu is for all of them.
            if item && !this.is_chosen(at) {
                this.select(at, cx);
            }
            cx.emit(ListEvent::Menu(if item { Spot::Item } else { Spot::List }, *place));
        }))
    }

    /// The room of the levels above, with a thin line for each.
    fn indent(&self, depth: usize, ui: &Ui) -> Div {
        div().flex_none().h_full().flex().children((0..depth).map(|_| {
            div()
                .h_full()
                .w(rems(ui.size.indent))
                .pl(rems(0.38))
                .child(div().h_full().w(px(1.)).bg(ui.palette.line.opacity(0.45)))
        }))
    }

    fn choice_row(
        &self,
        at: usize,
        index: usize,
        frame: Stateful<Div>,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let entry = &self.choices[index].row;
        let about = div().flex_none().max_w(rems(14.)).truncate().small(ui).opacity(0.8);
        self.clicks(at, frame, cx)
            .child(match &entry.icon {
                Some(own) => icon(own, &entry.label, ui).opacity(0.8),
                None => glyph("", ui),
            })
            .child(div().rest().truncate().child(entry.label.clone()))
            .child(about.child(entry.about.clone()))
            .when(entry.on, |row| row.child(glyph("\u{f00c}", ui)))
            .children(entry.key.as_ref().map(|key| keycap(key, ui.lit(key), ui)))
    }

    fn item_row(
        &self,
        at: usize,
        row: &ItemRow,
        frame: Stateful<Div>,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let palette = ui.palette;
        let entry = &self.catalog.entries[row.entry];
        let item = &entry.item;
        let selected = at == self.at;
        let strong = selected && self.focused;
        let quiet = palette.quiet(strong);
        let ground = if strong { palette.select } else { palette.surface };
        let small = |text: Div| text.flex_none().whitespace_nowrap().small(ui).text_color(quiet);
        let shown = self.stands_for(row).map(|at| self.item_of(at));
        let shown = shown.map(|item| self.other_name(item).unwrap_or(&item.name));
        let titled = row.hits.is_empty() && self.title(entry, &row.parts) != item.name;
        let branch = shown.or_else(|| self.other_name(item)).map(str::to_string);
        let branch = branch.or_else(|| titled.then(|| item.name.clone()));
        let copy = self.stands_for(row).map_or(item, |at| self.item_of(at));
        let sign = self.kind(copy).sign;
        // In a search, things from everywhere stand side by side.
        let searches = !self.ask.text.is_empty();
        let told = self.kind(item).obvious;
        let what = (searches && !told && self.width > 30.).then(|| self.kind(item).name);
        // Else nobody sees why it is here.
        let inside = item.inside.as_ref().filter(|_| row.inside);
        let what = inside.map(|inside| inside.says().to_string()).or(what);
        // What it belongs to, where neither its line nor its name says so.
        let holder = entry.parent.map(|at| self.item_of(at));
        let holder = holder.filter(|_| searches && row.depth == 0 && item.prefix.is_none());
        let above = holder.filter(|holder| !kind::only_holds(&holder.kind));
        let above = above.map(|holder| holder.name.clone());
        // Buttons for each row would take a third of the time of a letter.
        let hovered = self.hovered == Some(at);
        let renames = |edit: &&super::InlineEdit| edit.kind == EditKind::Name && edit.id == item.id;
        let name = match self.edit.as_ref().filter(|_| selected).filter(renames) {
            Some(edit) => self.inline_name_input(edit, ui).into_any_element(),
            None => self.name(at, entry, row, strong, ui).into_any_element(),
        };
        let time = small(div())
            .w_full()
            .text_right()
            .code()
            .when(hovered, |time| time.group_hover("row", |style| style.opacity(0.)))
            .child(self.when(entry, row));

        self.clicks(at, frame, cx)
            .when(hovered, |row| row.group("row"))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| this.hover(at, *on, cx)))
            .when(at % 2 == 1 && !selected && palette.stripe != palette.surface, |row| {
                row.bg(palette.stripe)
            })
            .when(entry.hidden || item.is("archived"), |row| row.opacity(0.7))
            .when(self.is_chosen(at) && !selected, |row| row.bg(palette.select.opacity(0.7)))
            .child(self.indent(row.depth, ui))
            .child(self.chevron(at, row, ui, cx).text_color(quiet))
            .child(face(item, &self.kind(item), strong.then_some(quiet), ground, ui))
            .child(name)
            .children(branch.map(|name| {
                small(div())
                    .flex_shrink(1.)
                    .min_w(rems(2.))
                    .max_w(rems(13.))
                    .across(0.25)
                    .child(div().code().child(sign.clone()))
                    .child(div().min_w_0().truncate().child(name))
            }))
            .children(
                above.map(|above| small(div()).flex_shrink(1.).min_w_0().truncate().child(above)),
            )
            .child(div().flex_1())
            .children(calls(item).map(|state| {
                let ink = if strong { palette.select_ink } else { palette.tone(state.tone) };
                small(div()).text_color(ink).child(state.text.clone())
            }))
            .children(self.parts(at, row, strong, ui, cx))
            .children(what.map(|what| small(div()).child(what)))
            .children(item.is("dirty").then(|| {
                div()
                    .id(("dirty", at))
                    .flex_none()
                    .size(rems(0.42))
                    .rounded_full()
                    .bg(if strong { quiet } else { palette.hue(36. / 360.) })
                    .tooltip(tip("Has changes that are not committed", None))
            }))
            .children(self.tags(at, item, quiet, ui, cx))
            .children(self.count(entry, row).map(small))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(rems(2.5))
                    .child(time)
                    .children(hovered.then(|| self.hover_actions(at, strong, ui, cx))),
            )
    }

    fn chevron(&self, at: usize, row: &ItemRow, ui: &Ui, cx: &Context<Self>) -> Stateful<Div> {
        let sign = match row.open {
            None => "",
            Some(true) => "\u{f0d7}",
            Some(false) => "\u{f0da}",
        };
        div()
            .id(("fold", at))
            .flex_none()
            .w(rems(0.75))
            .flex()
            .justify_center()
            .code()
            .text_size(rems(ui.size.icon * 0.85))
            .child(sign)
            .when(row.open.is_some(), |chevron| {
                chevron.on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    cx.emit(ListEvent::Focus);
                    if let Some(at) = this.leave_edit(at, window, cx) {
                        this.toggle(at, cx);
                    }
                }))
            })
    }

    fn name(
        &self,
        at: usize,
        entry: &Entry,
        row: &ItemRow,
        strong: bool,
        ui: &Ui,
    ) -> Stateful<Div> {
        let palette = ui.palette;
        let item = &entry.item;
        // Below its group, the prefix would only repeat it.
        let in_group = entry.parent.is_some_and(|at| self.item_of(at).kind == kind::GROUP);
        let repeats = row.depth > 0 && in_group;
        let prefix = item.prefix.as_deref().filter(|_| !repeats).unwrap_or("");
        let quiet = if strong { palette.select_ink.opacity(0.8) } else { palette.muted };
        let quiet = HighlightStyle {
            color: Some(quiet),
            font_weight: Some(FontWeight::NORMAL),
            ..HighlightStyle::default()
        };
        let hit = HighlightStyle {
            background_color: Some(if strong { palette.accent.opacity(0.3) } else { palette.hit }),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        // The search found it by the name that it has by itself.
        let shown = match row.hits.is_empty() {
            true => self.title(entry, &row.parts),
            false => item.name.as_str(),
        };
        let start = prefix.len();
        let hits = row.hits.iter().map(|hit| hit.start + start..hit.end + start);
        let marks = (start > 0).then_some((0..start, quiet)).into_iter();
        let marks = marks.chain(hits.map(|range| (range, hit)));
        let place = item
            .path
            .as_deref()
            .map(|path| self.host.world().show_path(path))
            .or_else(|| item.url.clone());
        let about =
            [item.about.clone(), place].into_iter().flatten().collect::<Vec<_>>().join("  ·  ");
        div()
            .id(("name", at))
            .min_w_0()
            .truncate()
            .child(StyledText::new(format!("{prefix}{shown}")).with_highlights(marks))
            .when(!about.is_empty(), |name| name.tooltip(tip(about, None)))
    }

    /// A dot in the hue of the tag and its last part. A narrow list needs its
    /// room for the names.
    fn tags(
        &self,
        at: usize,
        item: &Item,
        quiet: Hsla,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let room = match self.width {
            width if width < 30. => 0,
            width if width < 40. => 1,
            _ => 2,
        };
        let chips = &self.search.read(cx).chips;
        let asked = |name: &str| chips.iter().any(|chip| chip.strip_prefix('#') == Some(name));
        let mut tags = item.tags.iter().collect::<Vec<_>>();
        tags.sort_by_key(|name| !asked(name));
        tags.truncate(room);
        let one = |(index, name): (usize, &String)| {
            let short = name.rsplit('/').next().unwrap_or(name).to_string();
            let round = if ui.palette.mono { px(0.) } else { px(99.) };
            let dot = div().size(rems(0.4)).rounded(round).bg(hsla(hue_of(name), 0.45, 0.58, 1.));
            let view = match asked(name) {
                true => tag(&short, true, ui),
                false => div().across(0.25).small(ui).text_color(quiet).child(dot).child(short),
            };
            let (term, own) = (format!("#{name}"), name.clone());
            div()
                .id(("tag", at * 4 + index))
                .flex_none()
                .cursor_pointer()
                .tooltip(tip(format!("Only {term}"), None))
                .on_right(cx.listener(move |this, place, _, cx| {
                    cx.emit(ListEvent::Focus);
                    // "Edit tags" is for the selected item.
                    this.select(at, cx);
                    cx.emit(ListEvent::Menu(Spot::Tag(own.clone()), *place));
                }))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.search.update(cx, |search, cx| search.toggle(&term, cx));
                }))
                .child(view)
        };
        tags.into_iter().enumerate().map(one).collect()
    }

    /// How many it holds: `10`, or `3/10` during a search.
    fn count(&self, entry: &Entry, row: &ItemRow) -> Option<Div> {
        let (fit, all) = row.children;
        let copy = entry.children.iter().copied().find(|&at| self.is_copy(at));
        let sign = copy.map(|at| self.kind(self.item_of(at)).sign);
        let text = if fit < all { format!("{fit}/{all}") } else { all.to_string() };
        let count = div().code().flex().gap(rems(0.2));
        (all > 0).then(|| count.children(sign).child(text))
    }

    /// The time that the list is sorted by.
    pub fn when(&self, entry: &Entry, row: &ItemRow) -> String {
        // The badge names a worktree, and then the time is that of the worktree.
        let shown = self.stands_for(row).or(row.because);
        let item = shown.map_or(&entry.item, |at| self.item_of(at));
        let time = match self.ask.sort {
            Sort::Recent | Sort::Name => item.recent(),
            Sort::Opened => item.opened,
            Sort::Changed => item.changed,
            Sort::Created => item.created,
        };
        time.map(|then| age(self.ask.now, then)).unwrap_or_default()
    }

    /// Buttons over the time while the pointer is on the row, so that they
    /// take no room from the others. A row that scrolled away does not say
    /// that it lost the pointer, so the style of the group has the last word.
    fn hover_actions(
        &self,
        at: usize,
        strong: bool,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let palette = ui.palette;
        let button = |sign: &'static str, does: Command, event: ListEvent| {
            div()
                .id((does.id(), at))
                .px(rems(0.3))
                .rounded(palette.corner())
                .code()
                .cursor_pointer()
                .hover(move |style| style.bg(palette.accent).text_color(palette.accent_ink))
                .child(sign)
                .tooltip(tip(does.title(), Some(does.into())))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(ListEvent::Focus);
                    this.select(at, cx);
                    cx.emit(event.clone());
                }))
        };
        div()
            .absolute()
            .right_0()
            .top_0()
            .bottom_0()
            .flex()
            .items_center()
            .pl(rems(0.4))
            .bg(if strong { palette.select } else { palette.raised })
            .invisible()
            .group_hover("row", |style| style.visible())
            .child(button("\u{f08e}", Command::Open, ListEvent::Open))
            .child(button("\u{f141}", Command::Actions, ListEvent::Actions))
    }
}
