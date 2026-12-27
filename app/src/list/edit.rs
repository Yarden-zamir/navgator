//! Inline editing in the list pane: rename in the row (F2), tags with
//! completion and removal (Ctrl+T), and notes (Cmd+Shift+N) directly under
//! the selected row.
//!
//! Esc puts back, Enter saves, and a failed save keeps the text and shows why.

use super::{ListEvent, ListPane};
use crate::{
    components::{glyph, input, row, tag, Button, Kind},
    theme::Shapes,
    ui::Ui,
};
use gpui::{
    div, prelude::*, rems, AnyElement, Context, CursorStyle, Entity, FontWeight, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use navgator_core::{
    command::{Chord, Command, Mods},
    item::{Item, ItemId},
};
use std::collections::BTreeMap;

/// Rows rendered above and below the edited row when the inline editor pushes
/// rows down inside the list.
const EDIT_WINDOW: usize = 40;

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
    /// Current tags while editing tags.
    pub tags: Vec<String>,
    /// All items that it is for, when they are several, with their tags.
    pub others: Vec<(ItemId, Vec<String>)>,
    /// The tags that all of them had.
    common: Vec<String>,
    /// Known tag completions `(tag, item_count)` matching the typed prefix.
    pub suggestions: Vec<(String, usize)>,
    pub picked: Option<usize>,
    /// Last save error; when `Some`, the editor stays open and keeps its text.
    pub problem: Option<String>,
    _sub: Subscription,
}

impl InlineEdit {
    pub fn text(&self, cx: &gpui::App) -> String {
        self.input.read(cx).value().to_string()
    }

    /// Whether this edit opens a panel directly under the selected row.
    pub fn opens_under_row(&self) -> bool {
        matches!(self.kind, EditKind::Tags | EditKind::Note)
            || (self.kind == EditKind::Name && self.problem.is_some())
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
        let (initial, placeholder, tags) = match kind {
            EditKind::Name => (
                marked.name.unwrap_or_else(|| item.name.clone()),
                "Empty restores its own name",
                Vec::new(),
            ),
            EditKind::Tags => (String::new(), "Add a tag…", item.tags.clone()),
            EditKind::Note => (
                marked.note.unwrap_or_default(),
                "Write a note (searchable)…",
                Vec::new(),
            ),
        };
        let mut others = Vec::new();
        let (mut tags, mut placeholder) = (tags, placeholder.to_string());
        if kind == EditKind::Tags {
            let had = self.chosen_ids().into_iter().filter_map(|id| {
                let tags = self.catalog.get(&id)?.item.tags.clone();
                Some((id, tags))
            });
            others = had.collect();
        }
        if let Some((_, first)) = others.first() {
            // Tags that only some of them have stay as they are.
            tags.clone_from(first);
            tags.retain(|tag| others.iter().all(|(_, have)| have.contains(tag)));
            placeholder = format!("Add a tag to {} items…", others.len());
        }
        let input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(placeholder);
            if !initial.is_empty() {
                state.set_value(initial, window, cx);
            }
            state
        });
        let sub = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::Change) {
                this.edit_changed(window, cx);
            }
        });
        let focus_input = input.clone();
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
            _sub: sub,
        });
        self.update_tag_suggestions(cx);
        self.scroll_to_inline_editor();
        focus_input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    /// Scroll the inline-edit list so the editor panel directly below `self.at`
    /// (including suggestions and when `self.at` is the last row) is fully in view.
    fn scroll_to_inline_editor(&self) {
        if self.edit.as_ref().is_some_and(InlineEdit::opens_under_row) {
            let start = self.at.saturating_sub(EDIT_WINDOW);
            let editor_child_index = (self.at - start) + 1;
            self.edit_scroll.scroll_to_item(editor_child_index);
        }
    }

    pub fn cancel_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.take().is_some() {
            let search = self.search.read(cx).input.clone();
            search.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
    }

    fn edit_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else {
            return;
        };
        edit.problem = None;
        if edit.kind == EditKind::Tags {
            let text = edit.input.read(cx).value().to_string();
            // Space or comma commits the typed tag into a chip immediately.
            if text.ends_with(' ') || text.ends_with(',') {
                let rest = commit_tag_tokens(&text, &mut edit.tags);
                edit.input
                    .update(cx, |input, cx| input.set_value(rest, window, cx));
            }
            self.update_tag_suggestions(cx);
            self.scroll_to_inline_editor();
        }
        cx.notify();
    }

    fn update_tag_suggestions(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else {
            return;
        };
        if edit.kind != EditKind::Tags {
            edit.suggestions.clear();
            edit.picked = None;
            return;
        }
        let needle = edit
            .input
            .read(cx)
            .value()
            .trim()
            .trim_start_matches('#')
            .to_lowercase();
        let mut counts = BTreeMap::<String, usize>::new();
        for tag_name in self
            .catalog
            .entries
            .iter()
            .flat_map(|entry| &entry.item.tags)
        {
            if edit.tags.contains(tag_name) {
                continue;
            }
            if needle.is_empty() || tag_name.to_lowercase().contains(&needle) {
                *counts.entry(tag_name.clone()).or_default() += 1;
            }
        }
        let mut list = counts.into_iter().collect::<Vec<_>>();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        list.truncate(7);
        edit.suggestions = list;
        edit.picked = None;
    }

    pub fn remove_edit_tag(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(edit) = &mut self.edit {
            if index < edit.tags.len() {
                edit.tags.remove(index);
                edit.problem = None;
            }
        }
        self.update_tag_suggestions(cx);
        self.scroll_to_inline_editor();
        cx.notify();
    }

    pub fn accept_tag_suggestion(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = &mut self.edit else {
            return;
        };
        let Some((name, _)) = edit.suggestions.get(index).cloned() else {
            return;
        };
        if !edit.tags.contains(&name) {
            edit.tags.push(name);
        }
        edit.problem = None;
        edit.input
            .update(cx, |input, cx| input.set_value(String::new(), window, cx));
        self.update_tag_suggestions(cx);
        self.scroll_to_inline_editor();
        cx.notify();
    }

    pub fn commit_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.edit else {
            return;
        };
        let id = edit.id.clone();
        let kind = edit.kind;
        let raw = edit.input.read(cx).value().to_string();
        let result = match kind {
            EditKind::Name => {
                let trimmed = raw.trim();
                let name = (!trimmed.is_empty()).then(|| trimmed.to_string());
                self.host.mark(&id, |mark| mark.name = name)
            }
            EditKind::Note => {
                let trimmed = raw.trim();
                let note = (!trimmed.is_empty()).then(|| trimmed.to_string());
                self.host.mark(&id, |mark| mark.note = note)
            }
            EditKind::Tags => {
                let mut tags = edit.tags.clone();
                commit_tag_tokens(&raw, &mut tags);
                let saved = if edit.others.is_empty() {
                    self.host.mark(&id, |mark| mark.tags = Some(tags.clone()))
                } else {
                    let gone = |tag: &String| edit.common.contains(tag) && !tags.contains(tag);
                    edit.others.iter().try_for_each(|(id, had)| {
                        let mut all = had.clone();
                        all.retain(|tag| !gone(tag));
                        for tag in &tags {
                            if !all.contains(tag) {
                                all.push(tag.clone());
                            }
                        }
                        self.host.mark(id, |mark| mark.tags = Some(all))
                    })
                };
                if saved.is_ok() {
                    edit.tags = tags;
                }
                saved
            }
        };
        match result {
            Ok(()) => {
                self.edit = None;
                let search = self.search.read(cx).input.clone();
                search.update(cx, |input, cx| input.focus(window, cx));
                self.refresh(cx);
                cx.emit(ListEvent::Selected);
            }
            Err(problem) => {
                if let Some(edit) = &mut self.edit {
                    edit.problem = Some(problem.title);
                }
                self.scroll_to_inline_editor();
                cx.notify();
            }
        }
    }

    /// Handle a keystroke while an inline editor is open.
    /// Returns `true` if handled; `false` lets the text input handle it.
    pub fn edit_key(&mut self, chord: &Chord, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(edit) = &mut self.edit else {
            return false;
        };
        let plain = chord.mods == Mods::default();
        let kind = edit.kind;
        let count = edit.suggestions.len();
        let picked = edit.picked;
        let empty_input = edit.input.read(cx).value().is_empty();

        match chord.key.as_str() {
            "escape" if plain => {
                if picked.is_some() {
                    edit.picked = None;
                    cx.notify();
                } else {
                    self.cancel_edit(window, cx);
                }
                true
            }
            "enter" if plain => {
                if kind == EditKind::Tags {
                    if let Some(at) = picked {
                        self.accept_tag_suggestion(at, window, cx);
                        return true;
                    }
                }
                self.commit_edit(window, cx);
                true
            }
            "tab" if plain && kind == EditKind::Tags && count > 0 => {
                let at = picked.unwrap_or(0);
                self.accept_tag_suggestion(at, window, cx);
                true
            }
            "down" if plain && kind == EditKind::Tags && count > 0 => {
                edit.picked = Some(picked.map_or(0, |at| (at + 1) % count));
                cx.notify();
                true
            }
            "up" if plain && kind == EditKind::Tags && picked.is_some() => {
                edit.picked = picked.and_then(|at| at.checked_sub(1));
                cx.notify();
                true
            }
            "backspace"
                if plain && kind == EditKind::Tags && empty_input && !edit.tags.is_empty() =>
            {
                edit.tags.pop();
                edit.problem = None;
                self.update_tag_suggestions(cx);
                self.scroll_to_inline_editor();
                cx.notify();
                true
            }
            _ => false,
        }
    }

    /// Inline name editor rendered directly inside the selected row.
    pub(super) fn inline_name_input(&self, ui: &Ui) -> Option<AnyElement> {
        let edit = self.edit.as_ref()?;
        if edit.kind != EditKind::Name {
            return None;
        }
        let palette = ui.palette;
        Some(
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
                .border_color(if edit.problem.is_some() {
                    palette.error_ink
                } else {
                    palette.accent
                })
                .rounded(palette.corner())
                .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(input(&edit.input))
                .into_any_element(),
        )
    }

    /// Render the list with the inline editor inserted directly beneath the
    /// selected row, pushing rows below it down, and scrollable so even the
    /// last row's editor is completely visible.
    pub(super) fn body_with_inline_editor(
        &self,
        edit: &InlineEdit,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.lines.len();
        let at = self.at.min(count.saturating_sub(1));
        let start = at.saturating_sub(EDIT_WINDOW);
        let end = (at + EDIT_WINDOW + 1).min(count);
        let depth = self.row_at(at).map_or(0, |row| row.depth);

        let before = (start..=at)
            .map(|i| self.line(i, ui, cx))
            .collect::<Vec<_>>();
        let editor = self.inline_under_row(edit, depth, ui, cx);
        let after = ((at + 1)..end)
            .map(|i| self.line(i, ui, cx))
            .collect::<Vec<_>>();

        div()
            .id("rows-edit")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.edit_scroll)
            .pt(rems(0.3))
            .pb(rems(0.5))
            .flex()
            .flex_col()
            .children(before)
            .child(editor)
            .children(after)
            .into_any_element()
    }

    fn inline_under_row(
        &self,
        edit: &InlineEdit,
        depth: usize,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let indent = ui.size.side + ui.size.indent * depth as f32;
        let card = match edit.kind {
            EditKind::Name => div()
                .px(rems(0.5))
                .py(rems(0.3))
                .rounded(palette.corner())
                .bg(palette.error)
                .text_color(palette.error_ink)
                .text_size(rems(ui.size.small))
                .child(edit.problem.clone().unwrap_or_default())
                .into_any_element(),
            EditKind::Tags => self.inline_tags_panel(edit, ui, cx),
            EditKind::Note => self.inline_note_panel(edit, ui, cx),
        };
        div()
            .id("inline-editor-slot")
            .flex_none()
            .pl(rems(indent))
            .pr(rems(ui.size.side))
            .py(rems(0.3))
            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(card)
            .into_any_element()
    }

    fn edit_header(
        &self,
        sign: &'static str,
        title: &'static str,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        div()
            .flex()
            .items_center()
            .gap(rems(0.4))
            .text_size(rems(ui.size.small))
            .child(glyph(sign, ui).text_color(palette.accent))
            .child(div().font_weight(FontWeight::BOLD).child(title))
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
            )
            .into_any_element()
    }

    fn inline_tags_panel(&self, edit: &InlineEdit, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        let chips = edit.tags.iter().enumerate().map(|(index, name)| {
            tag(name, true, ui)
                .id(("edit-tag-chip", index))
                .child("×")
                .cursor(CursorStyle::PointingHand)
                .hover(|style| style.opacity(0.75))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.remove_edit_tag(index, cx);
                }))
                .into_any_element()
        });
        let suggestions = edit
            .suggestions
            .iter()
            .enumerate()
            .map(|(index, (name, count))| {
                row(
                    ("edit-tag-opt", index),
                    edit.picked == Some(index),
                    true,
                    ui,
                )
                .child(tag(name, false, ui))
                .child(
                    div()
                        .flex_1()
                        .text_right()
                        .text_size(rems(ui.size.small))
                        .opacity(0.8)
                        .child(format!("{count}")),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.accept_tag_suggestion(index, window, cx);
                }))
            });
        div()
            .p(rems(0.45))
            .flex()
            .flex_col()
            .gap(rems(0.35))
            .bg(palette.raised)
            .outlined(&palette)
            .border_color(palette.accent)
            .child(self.edit_header("\u{f02b}", "Tags", ui, cx))
            .child(
                div()
                    .px(rems(0.4))
                    .py(rems(0.25))
                    .min_h(rems(1.8))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(rems(0.3))
                    .bg(palette.surface)
                    .outlined(&palette)
                    .border_color(if edit.problem.is_some() {
                        palette.error_ink
                    } else {
                        palette.accent
                    })
                    .children(chips)
                    .child(div().flex_1().min_w(rems(6.)).child(input(&edit.input))),
            )
            .children(edit.problem.as_ref().map(|problem| {
                div()
                    .text_size(rems(ui.size.small))
                    .text_color(palette.error_ink)
                    .child(problem.clone())
            }))
            .when(!edit.suggestions.is_empty(), |bar| {
                bar.child(
                    div()
                        .id("edit-tag-suggestions")
                        .max_h(rems(ui.size.row * 4.5))
                        .overflow_y_scroll()
                        .outlined(&palette)
                        .border_color(palette.hairline)
                        .bg(palette.surface)
                        .children(suggestions),
                )
            })
            .into_any_element()
    }

    fn inline_note_panel(&self, edit: &InlineEdit, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        div()
            .p(rems(0.45))
            .flex()
            .flex_col()
            .gap(rems(0.35))
            .bg(palette.raised)
            .outlined(&palette)
            .border_color(palette.accent)
            .child(self.edit_header("\u{f249}", "Note", ui, cx))
            .child(
                div()
                    .px(rems(0.45))
                    .min_h(rems(1.8))
                    .flex()
                    .items_center()
                    .bg(palette.surface)
                    .outlined(&palette)
                    .border_color(if edit.problem.is_some() {
                        palette.error_ink
                    } else {
                        palette.accent
                    })
                    .child(input(&edit.input)),
            )
            .children(edit.problem.as_ref().map(|problem| {
                div()
                    .text_size(rems(ui.size.small))
                    .text_color(palette.error_ink)
                    .child(problem.clone())
            }))
            .into_any_element()
    }
}

/// Split space/comma-separated tokens from `text` into `tags`, deduplicating
/// and stripping leading `#`. Returns any trailing incomplete token (empty).
fn commit_tag_tokens(text: &str, tags: &mut Vec<String>) -> String {
    for part in text.split([',', ' ']) {
        let clean = part.trim().trim_start_matches('#');
        if !clean.is_empty() && !tags.iter().any(|have| have == clean) {
            tags.push(clean.to_string());
        }
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::commit_tag_tokens;

    #[test]
    fn tag_tokens_dedup_and_strip_hash() {
        let mut tags = vec!["mac".to_string()];
        commit_tag_tokens(" #tea, tea  rust ", &mut tags);
        assert_eq!(tags, ["mac", "tea", "rust"]);
    }
}
