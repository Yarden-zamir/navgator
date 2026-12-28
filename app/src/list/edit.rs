//! Edits in the list: the name in its row, the tags with completions and the
//! note right below it.
//!
//! Esc puts back, Enter saves, and a save that failed keeps the text and shows
//! why.

use super::{ListEvent, ListPane};
use crate::{
    components::{glyph, input, row, tag, wrong_text, Button, Kind},
    theme::Shapes,
    ui::Ui,
};
use gpui::{
    div, prelude::*, rems, AnyElement, App, Context, Div, Entity, MouseButton, SharedString,
    Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use navgator_core::{
    command::{Chord, Command, Mods},
    item::{Item, ItemId},
};
use std::collections::BTreeMap;

/// Rows above and below an open editor. The list with an editor in it draws
/// each of its rows.
const AROUND: usize = 40;
const SUGGESTED: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Name,
    Tags,
    Note,
}

pub struct InlineEdit {
    pub id: ItemId,
    pub kind: EditKind,
    pub input: Entity<InputState>,
    tags: Vec<String>,
    /// All items that it is for, when they are several, with their tags.
    others: Vec<(ItemId, Vec<String>)>,
    /// The tags that all of them had.
    common: Vec<String>,
    /// Known tags that fit the text, and how many items have them.
    suggestions: Vec<(String, usize)>,
    picked: Option<usize>,
    /// Why the last save failed.
    pub problem: Option<SharedString>,
    _changes: Subscription,
}

impl InlineEdit {
    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// It has something to show below the row.
    pub(super) fn opens_under_row(&self) -> bool {
        self.kind != EditKind::Name || self.problem.is_some()
    }

    fn clear(&self, window: &mut Window, cx: &mut Context<ListPane>) {
        self.input.update(cx, |input, cx| input.set_value("", window, cx));
    }
}

impl ListPane {
    pub fn editing(&self) -> Option<&InlineEdit> {
        self.edit.as_ref()
    }

    pub fn start_edit(
        &mut self,
        kind: EditKind,
        item: &Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let marked = self.host.marked(&item.id);
        let (mut tags, mut others) = (Vec::new(), Vec::new());
        let (text, hint) = match kind {
            EditKind::Name => (
                marked.name.unwrap_or_else(|| item.name.clone()),
                "Empty restores its own name".to_string(),
            ),
            EditKind::Note => {
                (marked.note.unwrap_or_default(), "Write a note (searchable)…".to_string())
            }
            EditKind::Tags => {
                let had = |id: ItemId| Some((self.catalog.get(&id)?.item.tags.clone(), id));
                let had = self.chosen_ids().into_iter().filter_map(had);
                others = had.map(|(tags, id)| (id, tags)).collect();
                let hint = match others.first() {
                    None => {
                        tags.clone_from(&item.tags);
                        "Add a tag…".to_string()
                    }
                    Some((_, first)) => {
                        // Tags that only some of them have stay as they are.
                        let all = |tag: &&String| others.iter().all(|(_, have)| have.contains(tag));
                        tags = first.iter().filter(all).cloned().collect();
                        format!("Add a tag to {} items…", others.len())
                    }
                };
                (String::new(), hint)
            }
        };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(hint).default_value(text));
        let changes = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.edit_changed(window, cx);
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.edit = Some(InlineEdit {
            id: item.id.clone(),
            kind,
            input,
            common: tags.clone(),
            others,
            tags,
            suggestions: Vec::new(),
            picked: None,
            problem: None,
            _changes: changes,
        });
        self.tags_changed(cx);
    }

    /// The editor below the row has to be in sight, also below the last one.
    fn show_editor(&self) {
        if self.edit.as_ref().is_some_and(InlineEdit::opens_under_row) {
            self.edit_scroll.scroll_to_item(self.at.min(AROUND) + 1);
        }
    }

    fn close_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit = None;
        let search = self.search.read(cx).input.clone();
        search.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.is_some() {
            self.close_edit(window, cx);
        }
    }

    fn edit_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else { return };
        let text = edit.text(cx);
        // A space or a comma ends a tag.
        if edit.kind == EditKind::Tags && text.ends_with([' ', ',']) {
            add_tags(&text, &mut edit.tags);
            edit.clear(window, cx);
        }
        self.tags_changed(cx);
    }

    /// The text or the tags are others now, so what goes with them is too.
    fn tags_changed(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else { return };
        edit.problem = None;
        if edit.kind == EditKind::Tags {
            let needle = edit.text(cx).trim().trim_start_matches('#').to_lowercase();
            let mut counts = BTreeMap::<&String, usize>::new();
            let known = self.catalog.entries.iter().flat_map(|entry| &entry.item.tags);
            let fits =
                |tag: &&String| !edit.tags.contains(tag) && tag.to_lowercase().contains(&needle);
            for tag in known.filter(fits) {
                *counts.entry(tag).or_default() += 1;
            }
            let mut found = counts.into_iter().collect::<Vec<_>>();
            // The sort is stable, so equal ones keep the order of the alphabet.
            found.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
            let found = found.into_iter().take(SUGGESTED);
            edit.suggestions = found.map(|(tag, count)| (tag.clone(), count)).collect();
            edit.picked = None;
            self.show_editor();
        }
        cx.notify();
    }

    fn accept_tag(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else { return };
        if let Some((name, _)) = edit.suggestions.get(at) {
            edit.tags.push(name.clone());
            edit.clear(window, cx);
            self.tags_changed(cx);
        }
    }

    pub fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else { return };
        let text = edit.text(cx);
        let line = Some(text.trim().to_string()).filter(|text| !text.is_empty());
        let saved = match edit.kind {
            EditKind::Name => self.host.mark(&edit.id, |mark| mark.name = line),
            EditKind::Note => self.host.mark(&edit.id, |mark| mark.note = line),
            EditKind::Tags => {
                let mut tags = edit.tags.clone();
                add_tags(&text, &mut tags);
                if edit.others.is_empty() {
                    self.host.mark(&edit.id, |mark| mark.tags = Some(tags))
                } else {
                    let gone = |tag: &String| edit.common.contains(tag) && !tags.contains(tag);
                    edit.others.iter().try_for_each(|(id, had)| {
                        let new = tags.iter().filter(|tag| !had.contains(tag));
                        let all = had.iter().filter(|tag| !gone(tag)).chain(new).cloned();
                        self.host.mark(id, |mark| mark.tags = Some(all.collect()))
                    })
                }
            }
        };
        if let Err(problem) = saved {
            edit.problem = Some(problem.title.into());
            self.show_editor();
            return cx.notify();
        }
        self.close_edit(window, cx);
        self.refresh(cx);
        cx.emit(ListEvent::Selected);
    }

    /// `false` lets the text field have the key.
    pub fn edit_key(&mut self, chord: &Chord, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.edit.as_mut().filter(|_| chord.mods == Mods::default()) else {
            return false;
        };
        // Only tags have suggestions.
        let (count, picked) = (edit.suggestions.len(), edit.picked);
        match (chord.key.as_str(), picked) {
            ("escape", Some(_)) => edit.picked = None,
            ("escape", None) => self.close_edit(window, cx),
            ("enter", None) => self.commit_edit(window, cx),
            ("enter" | "tab", Some(at)) => self.accept_tag(at, window, cx),
            ("tab", None) if count > 0 => self.accept_tag(0, window, cx),
            ("down", _) if count > 0 => {
                edit.picked = Some(picked.map_or(0, |at| (at + 1) % count));
            }
            ("up", Some(at)) => edit.picked = at.checked_sub(1),
            ("backspace", _) if !edit.tags.is_empty() && edit.text(cx).is_empty() => {
                edit.tags.pop();
                self.tags_changed(cx);
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    /// The field for a name, in its row.
    pub(super) fn inline_name_input(&self, edit: &InlineEdit, ui: &Ui) -> Div {
        let palette = ui.palette;
        div()
            .flex_1()
            .min_w(rems(8.))
            .h(rems((ui.size.row - 0.25).max(1.25)))
            .px(rems(0.35))
            .flex()
            .items_center()
            .bg(palette.surface)
            .text_color(palette.ink)
            .border_1()
            .border_color(edit_line(edit, ui))
            .rounded(palette.corner())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(input(&edit.input))
    }

    /// The list with the editor below the selected row. The rows after it move
    /// down.
    pub(super) fn body_with_inline_editor(
        &self,
        edit: &InlineEdit,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> AnyElement {
        let depth = self.row_at(self.at).map_or(0, |row| row.depth);
        let editor = div()
            .id("inline-editor-slot")
            .flex_none()
            .pl(rems(ui.size.side + ui.size.indent * depth as f32))
            .pr(rems(ui.size.side))
            .py(rems(0.3))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.editor(edit, ui, cx));
        let line = |at: usize| self.line(at, ui, cx);
        let end = (self.at + AROUND + 1).min(self.lines.len());
        div()
            .id("rows-edit")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.edit_scroll)
            .pt(rems(0.3))
            .pb(rems(0.5))
            .flex()
            .flex_col()
            .children((self.at.saturating_sub(AROUND)..=self.at).map(line))
            .child(editor)
            .children((self.at + 1..end).map(line))
            .into_any_element()
    }

    fn editor(&self, edit: &InlineEdit, ui: &Ui, cx: &Context<Self>) -> Div {
        let palette = ui.palette;
        let problem = edit.problem.clone();
        let field = div()
            .min_h(rems(1.8))
            .flex()
            .items_center()
            .bg(palette.surface)
            .outlined(&palette)
            .border_color(edit_line(edit, ui));
        let (sign, title, field) = match edit.kind {
            EditKind::Name => {
                return wrong_text(problem.unwrap_or_default(), ui)
                    .pad(0.5, 0.3)
                    .rounded(palette.corner())
                    .bg(palette.error)
            }
            EditKind::Note => ("\u{f249}", "Note", field.px(rems(0.45)).child(input(&edit.input))),
            EditKind::Tags => {
                let field = field
                    .pad(0.4, 0.25)
                    .flex_wrap()
                    .gap(rems(0.3))
                    .children(self.edited_tags(edit, ui, cx))
                    .child(div().flex_1().min_w(rems(6.)).child(input(&edit.input)));
                ("\u{f02b}", "Tags", field)
            }
        };
        let header = div()
            .across(0.4)
            .small(ui)
            .child(glyph(sign, ui).text_color(palette.accent))
            .child(div().bold().child(title))
            .child(div().flex_1())
            .child(
                Button::of(Command::Confirm, Kind::Hint)
                    .label("Save")
                    .on_click(cx.listener(|this, _, window, cx| this.commit_edit(window, cx))),
            )
            .child(
                Button::of(Command::Back, Kind::Hint)
                    .label("Cancel")
                    .on_click(cx.listener(|this, _, window, cx| this.cancel_edit(window, cx))),
            );
        div()
            .p(rems(0.45))
            .down(0.35)
            .bg(palette.raised)
            .outlined(&palette)
            .border_color(palette.accent)
            .child(header)
            .child(field)
            .children(problem.map(|problem| wrong_text(problem, ui)))
            .when(!edit.suggestions.is_empty(), |panel| {
                panel.child(self.suggested_tags(edit, ui, cx))
            })
    }

    /// A click takes a tag away.
    fn edited_tags(&self, edit: &InlineEdit, ui: &Ui, cx: &Context<Self>) -> Vec<impl IntoElement> {
        let one = |(at, name): (usize, &String)| {
            tag(name, true, ui)
                .id(("edit-tag-chip", at))
                .child("×")
                .cursor_pointer()
                .hover(|style| style.opacity(0.75))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if let Some(edit) = this.edit.as_mut().filter(|edit| at < edit.tags.len()) {
                        edit.tags.remove(at);
                    }
                    this.tags_changed(cx);
                }))
        };
        edit.tags.iter().enumerate().map(one).collect()
    }

    fn suggested_tags(&self, edit: &InlineEdit, ui: &Ui, cx: &Context<Self>) -> impl IntoElement {
        let one = |(at, (name, count)): (usize, &(String, usize))| {
            let count = div().flex_1().text_right().small(ui).opacity(0.8).child(count.to_string());
            row(("edit-tag-opt", at), edit.picked == Some(at), true, ui)
                .child(tag(name, false, ui))
                .child(count)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.accept_tag(at, window, cx);
                }))
        };
        div()
            .id("edit-tag-suggestions")
            .max_h(rems(ui.size.row * 4.5))
            .overflow_y_scroll()
            .outlined(&ui.palette)
            .border_color(ui.palette.hairline)
            .bg(ui.palette.surface)
            .children(edit.suggestions.iter().enumerate().map(one))
    }
}

/// The border of its field.
fn edit_line(edit: &InlineEdit, ui: &Ui) -> gpui::Hsla {
    if edit.problem.is_some() {
        ui.palette.error_ink
    } else {
        ui.palette.accent
    }
}

/// Take the words of a text as tags, each one once and without its `#`.
fn add_tags(text: &str, tags: &mut Vec<String>) {
    for word in text.split([',', ' ']) {
        let name = word.trim().trim_start_matches('#');
        if !name.is_empty() && !tags.iter().any(|have| have == name) {
            tags.push(name.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::add_tags;

    #[test]
    fn a_text_becomes_tags() {
        let mut tags = vec!["mac".to_string()];
        add_tags(" #tea, tea  rust ", &mut tags);
        assert_eq!(tags, ["mac", "tea", "rust"]);
    }
}
