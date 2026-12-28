//! Draw the left pane.

use super::{Line, ListEvent, ListPane};
use crate::{
    choice,
    components::{glyph, icon, item_icon, keycap, row, spinner, tag, tip, Button, Kind, Pane},
    context::Spot,
    theme::{eyes, hue_of, MONO},
    time::age,
    ui::{Does, Ui},
};
use gpui::{
    deferred, div, prelude::*, px, rems, uniform_list, AnyElement, ClickEvent, Context,
    CursorStyle, Div, FontWeight, HighlightStyle, MouseButton, MouseDownEvent, Stateful,
    StyledText, Window,
};
use navgator_core::{
    catalog::Entry,
    command::Command,
    config::Sort,
    item::kind,
    list::{ItemRow, Row},
};
use std::ops::Range;

impl Render for ListPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let header = self.header(&ui, cx);
        let popover = self
            .search
            .update(cx, |search, cx| search.popover(cx))
            .map(|options| deferred(div().absolute().top(px(2.)).left(rems(3.4)).child(options)));
        let body = div()
            .size_full()
            .child(self.body(&ui, cx))
            .children(popover);
        div()
            .id("list")
            .size_full()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(ListEvent::Focus)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, event: &MouseDownEvent, _, cx| {
                    cx.emit(ListEvent::Menu(Spot::List, event.position));
                }),
            )
            .child(Pane::new("list-pane", self.focused, header, body))
    }
}

impl ListPane {
    fn header(&self, ui: &Ui, cx: &Context<Self>) -> Div {
        let palette = ui.palette;
        let last = self.lines.len().saturating_sub(1).max(1);
        let look = self.at as f32 / last as f32;
        let searching = !self.ask.text.is_empty();
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(rems(0.5))
            .pl(rems(ui.size.pane + 0.1))
            .pr(rems(ui.size.pane * 0.7))
            .child(
                eyes(palette, look, self.busy)
                    .flex_none()
                    .h(rems(0.85))
                    .w(rems(1.95)),
            )
            .child(div().flex_1().min_w_0().h_full().child(self.search.clone()))
            .when(self.beyond, |header| header.child(spinner("beyond", cx)))
            .when(self.chosen.len() > 1, |header| {
                header.child(
                    div()
                        .flex_none()
                        .px(rems(0.4))
                        .rounded(palette.corner())
                        .bg(palette.accent)
                        .text_color(palette.accent_ink)
                        .text_size(rems(ui.size.small))
                        .child(format!("{} selected", self.chosen.len())),
                )
            })
            .when(searching && self.chosen.len() < 2, |header| {
                header.child(
                    div()
                        .flex_none()
                        .font_family(MONO)
                        .text_size(rems(ui.size.small))
                        .text_color(palette.muted)
                        .child(format!("{}/{}", self.view.found, self.view.total)),
                )
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .child(
                        Button::of(Command::Sort, Kind::Tool)
                            .icon(choice::sort_icon(self.ask.sort)),
                    )
                    .child(Button::of(Command::Group, Kind::Tool).on(self.ask.group))
                    .child(Button::of(Command::Create, Kind::Tool)),
            )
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
        .pt(rems(0.3))
        .pb(rems(0.3))
        .into_any_element()
    }

    /// Never a blank list: say why, and offer the ways on.
    fn empty(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let search = self.search.read(cx);
        let command = search.command().is_some();
        let text = search.text();
        let chips = search.chips.clone();
        let page = div()
            .p(rems(ui.size.pane + 0.5))
            .flex()
            .flex_col()
            .items_start()
            .gap(rems(0.6))
            .text_color(ui.palette.muted);
        if self.beyond {
            return page
                .child(
                    div()
                        .flex()
                        .gap(rems(0.5))
                        .child(spinner("look-beyond", cx))
                        .child("Not in your lists. Asking the sources"),
                )
                .into_any_element();
        }
        if text.is_empty() && self.busy {
            return page
                .child(
                    div()
                        .flex()
                        .gap(rems(0.5))
                        .child(spinner("first-look", cx))
                        .child("Looking for your things"),
                )
                .into_any_element();
        }
        if text.is_empty() {
            return page
                .child("Nothing here yet. Tell navgator where to look.")
                .child(Button::of(Command::Sources, Kind::Primary))
                .into_any_element();
        }
        page.child(format!("Nothing matches {text}"))
            .children(chips.into_iter().enumerate().map(|(index, chip)| {
                Button::new(
                    format!("drop-{index}"),
                    format!("Without {chip}"),
                    Kind::Plain,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.search
                        .update(cx, |search, cx| search.toggle(&chip, window, cx));
                }))
            }))
            .when(!command, |page| {
                page.child(Button::of(Command::Create, Kind::Plain).label("Make something new"))
            })
            .into_any_element()
    }

    pub(super) fn line(&self, at: usize, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        // While an item is on its way, no other one is selected.
        let selected = at == self.at && self.waiting().is_none();
        let frame = row(("row", at), selected, self.focused, ui);
        match (self.lines[at], self.row(at)) {
            (_, Some(Row::Item(row))) => self.item_row(at, row, frame, ui, cx),
            (_, Some(Row::More { hidden, depth, .. })) => self
                .clicks(at, frame, cx)
                .child(self.indent(*depth, ui))
                // Where the names of the others start.
                .child(
                    div()
                        .flex_none()
                        .w(rems(0.75 + ui.size.gap + ui.size.icon * 1.2)),
                )
                .child(
                    div()
                        .text_size(rems(ui.size.small))
                        .opacity(0.8)
                        .child(format!("Show {hidden} more")),
                )
                .into_any_element(),
            (_, Some(Row::Title(title))) => div()
                .h(rems(ui.size.row))
                .px(rems(ui.size.side + 0.3))
                .flex()
                .items_end()
                .pb(rems(0.2))
                .text_size(rems(ui.size.small))
                .font_weight(FontWeight::BOLD)
                .text_color(ui.palette.muted)
                .child(title.clone())
                .into_any_element(),
            (Line::Choice(index), _) => self.choice_row(at, index, frame, ui, cx),
            _ => self
                .clicks(at, frame, cx)
                .when(!selected, |row| row.text_color(ui.palette.muted))
                .child(self.indent(0, ui))
                .child(glyph("\u{f067}", ui))
                .child(Command::Sources.title())
                .into_any_element(),
        }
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
    fn clicks(&self, at: usize, row: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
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
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                let Some(at) = this.leave_edit(at, window, cx) else {
                    return;
                };
                cx.emit(ListEvent::Focus);
                let spot = match this.row_at(at) {
                    // The menu is for all of them.
                    Some(_) if this.is_chosen(at) => Spot::Item,
                    Some(_) => {
                        this.select(at, cx);
                        Spot::Item
                    }
                    None => Spot::List,
                };
                cx.emit(ListEvent::Menu(spot, event.position));
            }),
        )
    }

    /// The room of the levels above, with a thin line for each.
    fn indent(&self, depth: usize, ui: &Ui) -> Div {
        div()
            .flex_none()
            .h_full()
            .flex()
            .children((0..depth).map(|_| {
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
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = &self.choices[index].row;
        self.clicks(at, frame, cx)
            .child(match &entry.icon {
                Some(own) => icon(own, &entry.label, ui).opacity(0.8),
                None => glyph("", ui),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(entry.label.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .max_w(rems(14.))
                    .truncate()
                    .text_size(rems(ui.size.small))
                    .opacity(0.8)
                    .child(entry.about.clone()),
            )
            .when(entry.on, |row| row.child(glyph("\u{f00c}", ui)))
            .children(entry.key.as_ref().map(|key| keycap(key, ui.lit(key), ui)))
            .into_any_element()
    }

    fn item_row(
        &self,
        at: usize,
        row: &ItemRow,
        frame: Stateful<Div>,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let entry = &self.catalog.entries[row.entry];
        let selected = at == self.at;
        let strong = selected && self.focused;
        let quiet = if strong {
            palette.select_ink.opacity(0.85)
        } else {
            palette.muted
        };
        let small = |text: Div| {
            text.flex_none()
                .whitespace_nowrap()
                .text_size(rems(ui.size.small))
                .text_color(quiet)
        };
        let named = self
            .stands_for(row)
            .map(|at| &self.catalog.entries[at].item)
            .map(|item| item.other_branch().unwrap_or(&item.name))
            .or_else(|| entry.item.other_branch())
            .map(str::to_string);
        let archived = entry.item.is("archived");
        // Buttons for each row would take a third of the time of a letter.
        let hovered = self.hovered == Some(at);

        let editing_name = selected
            && self
                .edit
                .as_ref()
                .is_some_and(|e| e.kind == super::EditKind::Name && e.id == entry.item.id);
        let name_el = if editing_name {
            self.inline_name_input(ui)
                .unwrap_or_else(|| self.name(at, entry, row, strong, ui).into_any_element())
        } else {
            self.name(at, entry, row, strong, ui).into_any_element()
        };

        self.clicks(at, frame, cx)
            .when(hovered, |row| row.group("row"))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| this.hover(at, *on, cx)))
            .when(
                at % 2 == 1 && !selected && palette.stripe != palette.surface,
                |row| row.bg(palette.stripe),
            )
            .when(entry.hidden || archived, |row| row.opacity(0.7))
            .when(self.is_chosen(at) && !selected, |row| {
                row.bg(palette.select.opacity(0.7))
            })
            .child(self.indent(row.depth, ui))
            .child(self.chevron(at, row, ui, cx).text_color(quiet))
            .child(item_icon(&entry.item, strong.then_some(quiet), ui))
            .child(name_el)
            .children(named.map(|name| {
                small(div())
                    .flex_shrink(1.)
                    .min_w(rems(2.))
                    .max_w(rems(13.))
                    .flex()
                    .items_center()
                    .gap(rems(0.25))
                    .child(div().font_family(MONO).child("\u{e725}"))
                    .child(div().min_w_0().truncate().child(name))
            }))
            .child(div().flex_1())
            .when(entry.item.is("dirty"), |row| {
                row.child(
                    div()
                        .id(("dirty", at))
                        .flex_none()
                        .size(rems(0.42))
                        .rounded_full()
                        .bg(if strong {
                            quiet
                        } else {
                            palette.hue(36. / 360.)
                        })
                        .tooltip(tip("Has changes that are not committed", None)),
                )
            })
            .children(self.tags(at, entry, strong, ui, cx))
            .children(self.count(entry, row, ui).map(small))
            .child(
                div()
                    .relative()
                    .flex_none()
                    .w(rems(2.5))
                    .child(
                        small(div())
                            .w_full()
                            .text_right()
                            .font_family(MONO)
                            .when(hovered, |time| {
                                time.group_hover("row", |style| style.opacity(0.))
                            })
                            .child(self.when(entry, row)),
                    )
                    .children(hovered.then(|| self.hover_actions(at, selected, strong, ui, cx))),
            )
            .into_any_element()
    }

    fn chevron(&self, at: usize, row: &ItemRow, ui: &Ui, cx: &mut Context<Self>) -> Stateful<Div> {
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
            .font_family(MONO)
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
        let above = entry.parent.map(|at| &self.catalog.entries[at].item);
        let below_group = row.depth > 0 && above.is_some_and(|item| item.kind == kind::GROUP);
        let prefix = item
            .prefix
            .as_deref()
            .filter(|_| !below_group)
            .unwrap_or("");
        let text = format!("{prefix}{}", item.name);
        let quiet = if strong {
            palette.select_ink.opacity(0.8)
        } else {
            palette.muted
        };
        let hit = HighlightStyle {
            background_color: Some(if strong {
                palette.accent.opacity(0.3)
            } else {
                palette.hit
            }),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let start = prefix.len();
        let mut marks = Vec::new();
        if start > 0 {
            marks.push((
                0..start,
                HighlightStyle {
                    color: Some(quiet),
                    font_weight: Some(FontWeight::NORMAL),
                    ..HighlightStyle::default()
                },
            ));
        }
        marks.extend(
            row.hits
                .iter()
                .map(|range| (range.start + start..range.end + start, hit)),
        );
        let place = item
            .path
            .as_deref()
            .map(|path| self.host.world().show_path(path))
            .or_else(|| item.url.clone());
        let about = [item.about.clone(), place]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  ·  ");
        div()
            .id(("name", at))
            .min_w_0()
            .truncate()
            .child(StyledText::new(text).with_highlights(marks))
            .when(!about.is_empty(), |name| name.tooltip(tip(about, None)))
    }

    /// A dot in the hue of the tag and its last part. A narrow list needs its
    /// room for the names.
    fn tags(
        &self,
        at: usize,
        entry: &Entry,
        strong: bool,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let room = match self.width {
            width if width < 30. => 0,
            width if width < 40. => 1,
            _ => 2,
        };
        let chips = &self.search.read(cx).chips;
        let asked = |name: &str| {
            chips
                .iter()
                .any(|chip| chip.strip_prefix('#') == Some(name))
        };
        let mut tags = entry.item.tags.iter().collect::<Vec<_>>();
        tags.sort_by_key(|name| !asked(name));
        tags.truncate(room);
        let palette = ui.palette;
        tags.into_iter()
            .enumerate()
            .map(|(index, name)| {
                let on = asked(name);
                let term = format!("#{name}");
                let own = name.clone();
                let short = name.rsplit('/').next().unwrap_or(name).to_string();
                div()
                    .id(("tag", at * 4 + index))
                    .flex_none()
                    .cursor(CursorStyle::PointingHand)
                    .tooltip(tip(format!("Only {term}"), None))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            cx.emit(ListEvent::Focus);
                            // "Edit tags" is for the selected item.
                            this.select(at, cx);
                            cx.emit(ListEvent::Menu(Spot::Tag(own.clone()), event.position));
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.search
                            .update(cx, |search, cx| search.toggle(&term, window, cx));
                    }))
                    .child(if on {
                        tag(&short, true, ui)
                    } else {
                        div()
                            .flex()
                            .items_center()
                            .gap(rems(0.25))
                            .text_size(rems(ui.size.small))
                            .text_color(if strong {
                                palette.select_ink.opacity(0.85)
                            } else {
                                palette.muted
                            })
                            .child(
                                div()
                                    .size(rems(0.4))
                                    .rounded(if palette.mono { px(0.) } else { px(99.) })
                                    .bg(gpui::hsla(hue_of(name), 0.45, 0.58, 1.)),
                            )
                            .child(short)
                    })
                    .into_any_element()
            })
            .collect()
    }

    /// How many it holds: `10`, or `3/10` during a search.
    fn count(&self, entry: &Entry, row: &ItemRow, _: &Ui) -> Option<Div> {
        let (fit, all) = row.children;
        let worktrees = entry
            .children
            .iter()
            .any(|&at| self.catalog.entries[at].item.kind == kind::WORKTREE);
        (all > 0).then(|| {
            let text = if fit < all {
                format!("{fit}/{all}")
            } else {
                all.to_string()
            };
            div()
                .font_family(MONO)
                .flex()
                .gap(rems(0.2))
                .children(worktrees.then_some("\u{e725}"))
                .child(text)
        })
    }

    /// The time that the list is sorted by.
    pub fn when(&self, entry: &Entry, row: &ItemRow) -> String {
        let time = |entry: &Entry| match self.ask.sort {
            Sort::Recent | Sort::Name => entry.item.recent(),
            Sort::Opened => entry.item.opened,
            Sort::Changed => entry.item.changed,
            Sort::Created => entry.item.created,
        };
        // The badge names a worktree, and then the time is that of the worktree.
        let shown = self.stands_for(row).or(row.because);
        time(shown.map_or(entry, |at| &self.catalog.entries[at]))
            .map_or_else(String::new, |then| age(self.ask.now, then))
    }

    /// Buttons over the time while the pointer is on the row, so that they
    /// take no room from the others. A row that scrolled away does not say
    /// that it lost the pointer, so the style of the group has the last word.
    fn hover_actions(
        &self,
        at: usize,
        selected: bool,
        strong: bool,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = ui.palette;
        let fill = match (selected, strong) {
            (true, true) => palette.select,
            _ => palette.raised,
        };
        let button = |id: &'static str, sign: &'static str, does: Command, event: ListEvent| {
            div()
                .id((id, at))
                .px(rems(0.3))
                .rounded(palette.corner())
                .font_family(MONO)
                .cursor(CursorStyle::PointingHand)
                .hover(move |style| style.bg(palette.accent).text_color(palette.accent_ink))
                .child(sign)
                .tooltip(tip(does.title(), Some(Does::from(does))))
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
            .bg(fill)
            .invisible()
            .group_hover("row", |style| style.visible())
            .child(button("open", "\u{f08e}", Command::Open, ListEvent::Open))
            .child(button(
                "more",
                "\u{f141}",
                Command::Actions,
                ListEvent::Actions,
            ))
    }
}
