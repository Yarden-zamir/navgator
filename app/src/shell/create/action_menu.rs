//! The action menu with "+ Add an action", in-place action editor (Cmd+E),
//! "Try it", and hiding / moving up plugin actions.

use crate::{
    choice::sign,
    components::{field, glyph, icon, input, keycap, row, tip, Button, Dialog, Field, Kind},
    keys,
    shell::{cards::segments, Overlay, Shell},
    theme::MONO,
    ui::{Does, Ui},
};
use gpui::{
    div, prelude::*, rems, AnyElement, Context, CursorStyle, Entity, FontWeight, Keystroke,
    SharedString, Subscription, Window,
};
use gpui_component::input::{InputEvent, InputState};
use navgator_core::{
    command::{Chord, Command, Mods},
    config::{UserAction, FILE},
    edit,
    item::Item,
    list::rule_count,
    plugin::Action,
    problem::Problem,
    user,
    world::Place,
};
use serde_json::{json, Value};
use std::sync::Arc;

/// Curated glyphs for the action icon picker.
const ICONS: &[(&str, &str)] = &[
    ("\u{f0e7}", "Bolt"),
    ("\u{f120}", "Terminal"),
    ("\u{f044}", "Editor"),
    ("\u{f08e}", "Open"),
    ("\u{f0ac}", "Web"),
    ("\u{f04b}", "Run"),
    ("\u{f0c3}", "Test"),
    ("\u{f0ad}", "Tool"),
    ("\u{e725}", "Git"),
    ("\u{f07b}", "Folder"),
    ("\u{f135}", "Launch"),
    ("\u{f005}", "Star"),
];

/// Placeholder variables offered as clickable chips in the action editor.
const BASE_VARS: &[&str] = &["{path}", "{name}", "{url}", "{site}", "{id}"];

#[derive(Clone, Debug)]
pub enum ActionEntry {
    Action { action: Action, hidden: bool },
    ToggleHidden(usize),
    Add,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorFocus {
    Label,
    Command,
    When,
}

pub struct ActionEditor {
    /// `Some(id)` when editing an existing user action; `None` for a new one.
    pub editing_id: Option<String>,
    pub label: Entity<InputState>,
    pub icon: String,
    /// `false` = Program (`run`), `true` = Address (`open`).
    pub is_url: bool,
    pub command: Entity<InputState>,
    pub terminal: bool,
    pub when: Entity<InputState>,
    /// Key chord string in `[keys]` (e.g. `"cmd+shift+t"`).
    pub key: Option<String>,
    pub recording_key: bool,
    pub focus: EditorFocus,
    pub problem: Option<String>,
    _subs: Vec<Subscription>,
}

impl ActionEditor {
    pub fn input(&self) -> Option<Entity<InputState>> {
        if self.recording_key {
            return None;
        }
        Some(match self.focus {
            EditorFocus::Label => self.label.clone(),
            EditorFocus::Command => self.command.clone(),
            EditorFocus::When => self.when.clone(),
        })
    }

    pub fn draft(&self, id: String, cx: &gpui::App) -> UserAction {
        let label = self.label.read(cx).value().trim().to_string();
        let raw = self.command.read(cx).value().trim().to_string();
        let when = self.when.read(cx).value().trim().to_string();
        let (run, open) = if self.is_url {
            (Vec::new(), (!raw.is_empty()).then_some(raw))
        } else {
            (split_args(&raw), None)
        };
        UserAction {
            id,
            label,
            icon: (!self.icon.is_empty()).then(|| self.icon.clone()),
            when,
            run,
            open,
            terminal: !self.is_url && self.terminal,
            folder: None,
            confirm: None,
            rank: None,
        }
    }
}

pub struct ActionMenu {
    pub title: SharedString,
    pub item: Arc<Item>,
    pub entries: Vec<ActionEntry>,
    pub show_hidden: bool,
    pub text: String,
    pub shown: Vec<usize>,
    pub at: usize,
    pub editor: Option<ActionEditor>,
}

impl ActionMenu {
    pub fn input(&self) -> Option<Entity<InputState>> {
        self.editor.as_ref().and_then(ActionEditor::input)
    }

    pub fn filter(&mut self) {
        let needle = self.text.trim().to_lowercase();
        let words: Vec<&str> = needle.split_whitespace().collect();
        self.shown = self
            .entries
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| match entry {
                ActionEntry::Action { action, .. } => {
                    let label = action.label.to_lowercase();
                    let plugin = action.plugin.to_lowercase();
                    words
                        .iter()
                        .all(|word| label.contains(word) || plugin.contains(word))
                        .then_some(index)
                }
                ActionEntry::ToggleHidden(_) => words.is_empty().then_some(index),
                ActionEntry::Add => {
                    let matches = words.is_empty()
                        || words.iter().all(|word| "add an action new".contains(word));
                    matches.then_some(index)
                }
            })
            .collect();
        if self.at >= self.shown.len() {
            self.at = self.shown.len().saturating_sub(1);
        }
    }

    fn selected_entry(&self) -> Option<&ActionEntry> {
        let index = *self.shown.get(self.at)?;
        self.entries.get(index)
    }
}

impl Shell {
    /// Open the action menu for the currently selected target item.
    pub(crate) fn show_action_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return self.say("Nothing is selected", window, cx);
        };
        let above = self
            .host
            .catalog()
            .get(&target.id)
            .and_then(|entry| entry.above.last().cloned());
        let title = match above {
            Some(above) => format!("{above} / {}", target.name),
            None => target.name.clone(),
        };
        let entries = self.build_action_entries(&target, false);
        let mut menu = ActionMenu {
            title: title.into(),
            item: target,
            entries,
            show_hidden: false,
            text: String::new(),
            shown: Vec::new(),
            at: 0,
            editor: None,
        };
        menu.filter();
        self.show_overlay(Overlay::Actions(Box::new(menu)), window, cx);
    }

    fn build_action_entries(&self, item: &Item, show_hidden: bool) -> Vec<ActionEntry> {
        let all = self.host.all_actions(item);
        let hidden_count = all.iter().filter(|(_, hidden)| *hidden).count();
        let mut entries = Vec::new();
        for (action, hidden) in all {
            if !hidden || show_hidden {
                entries.push(ActionEntry::Action { action, hidden });
            }
        }
        if hidden_count > 0 {
            entries.push(ActionEntry::ToggleHidden(hidden_count));
        }
        entries.push(ActionEntry::Add);
        entries
    }

    fn refresh_action_menu(&mut self, cx: &mut Context<Self>) {
        let (item, show_hidden) = match &self.overlay {
            Some(Overlay::Actions(menu)) => (Arc::clone(&menu.item), menu.show_hidden),
            _ => return,
        };
        let entries = self.build_action_entries(&item, show_hidden);
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            menu.entries = entries;
            menu.filter();
        }
        // Keep Shell::actions in sync for Enter and footer hints.
        self.actions = self.host.actions(&item);
        let actions = self.actions.clone();
        self.list.update(cx, |list, _| list.actions = actions);
        cx.notify();
    }

    /// Open the inline action editor inside the action menu.
    pub(crate) fn open_action_editor(
        &mut self,
        existing: Option<&UserAction>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editing_id = existing.map(|action| action.id.clone());
        let init_label = existing
            .map(|action| action.label.clone())
            .unwrap_or_default();
        let init_icon = existing
            .and_then(|action| action.icon.clone())
            .unwrap_or_else(|| ICONS[0].0.to_string());
        let is_url = existing.is_some_and(|action| action.open.is_some());
        let init_cmd = existing
            .map(|action| {
                action
                    .open
                    .clone()
                    .unwrap_or_else(|| join_args(&action.run))
            })
            .unwrap_or_else(|| "open -a Terminal {path}".to_string());
        let terminal = existing.is_some_and(|action| action.terminal);
        let init_when = existing
            .map(|action| action.when.clone())
            .unwrap_or_default();
        let key = editing_id.as_ref().and_then(|id| {
            self.config
                .keys
                .iter()
                .find(|(_, target)| *target == id)
                .map(|(chord, _)| chord.clone())
        });

        let label = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("Such as Open in Ghostty");
            state.set_value(init_label, window, cx);
            state
        });
        let command = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(if is_url {
                "https://example.com/{name}"
            } else {
                "code {path}"
            });
            state.set_value(init_cmd, window, cx);
            state
        });
        let when = cx.new(|cx| {
            let mut state =
                InputState::new(window, cx).placeholder("Empty = all items (e.g. lang:rust)");
            state.set_value(init_when, window, cx);
            state
        });
        let subs = vec![
            cx.subscribe_in(&label, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Focus) {
                    this.set_editor_focus(EditorFocus::Label, cx);
                } else if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&command, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Focus) {
                    this.set_editor_focus(EditorFocus::Command, cx);
                } else if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe_in(&when, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Focus) {
                    this.set_editor_focus(EditorFocus::When, cx);
                } else if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            menu.editor = Some(ActionEditor {
                editing_id,
                label,
                icon: init_icon,
                is_url,
                command,
                terminal,
                when,
                key,
                recording_key: false,
                focus: EditorFocus::Label,
                problem: None,
                _subs: subs,
            });
        }
        self.apply_focus(window, cx);
        cx.notify();
    }

    fn set_editor_focus(&mut self, focus: EditorFocus, cx: &mut Context<Self>) {
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            if let Some(editor) = &mut menu.editor {
                editor.focus = focus;
                editor.recording_key = false;
                cx.notify();
            }
        }
    }

    pub(crate) fn pick_action_at(
        &mut self,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let picked = match &self.overlay {
            Some(Overlay::Actions(menu)) => {
                let index = menu.shown.get(at).copied();
                index
                    .and_then(|i| menu.entries.get(i).cloned())
                    .map(|entry| (entry, Arc::clone(&menu.item)))
            }
            _ => None,
        };
        let Some((entry, item)) = picked else {
            return;
        };
        match entry {
            ActionEntry::Action { action, hidden } => {
                if hidden {
                    self.toggle_hide_plugin_action(&action, false, window, cx);
                } else {
                    self.close(window, cx);
                    self.start(action, Some(item), window, cx);
                }
            }
            ActionEntry::ToggleHidden(_) => {
                if let Some(Overlay::Actions(menu)) = &mut self.overlay {
                    menu.show_hidden = !menu.show_hidden;
                }
                self.refresh_action_menu(cx);
            }
            ActionEntry::Add => {
                self.open_action_editor(None, window, cx);
            }
        }
    }

    /// Edit the user action with `id` inside the action menu.
    pub(crate) fn edit_user_action(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let existing = self
            .config
            .actions
            .iter()
            .find(|action| action.id == id)
            .cloned();
        if let Some(existing) = existing {
            self.open_action_editor(Some(&existing), window, cx);
        }
    }

    /// Hide or unhide a plugin action in `config.toml`.
    pub fn toggle_hide_plugin_action(
        &mut self,
        action: &Action,
        hide: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = format!("{}:{}", action.plugin, action.id);
        let mut overrides = self.config.action_overrides.clone();
        let entry = overrides.entry(key.clone()).or_default();
        entry.hide = hide;
        if !entry.hide && entry.rank.is_none() {
            overrides.remove(&key);
        }
        let value = match serde_json::to_value(&overrides) {
            Ok(val) => val,
            Err(error) => {
                return self.trouble(
                    Problem::new("Cannot update action settings").because(error),
                    window,
                    cx,
                );
            }
        };
        let path_val = if overrides.is_empty() {
            Value::Null
        } else {
            value
        };
        self.set("action_overrides", &path_val, window, cx);
        self.refresh_action_menu(cx);
    }

    /// Move a plugin action up in rank, persisting to `config.toml`.
    pub fn move_plugin_action_up(
        &mut self,
        action: &Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Overlay::Actions(menu)) = &self.overlay else {
            return;
        };
        let visible: Vec<&Action> = menu
            .entries
            .iter()
            .filter_map(|entry| match entry {
                ActionEntry::Action {
                    action,
                    hidden: false,
                } => Some(action),
                _ => None,
            })
            .collect();
        let pos = visible
            .iter()
            .position(|one| one.plugin == action.plugin && one.id == action.id);
        let new_rank = match pos {
            Some(0) | None => action.rank + 10,
            Some(index) => visible[index - 1].rank + 1,
        };
        let key = format!("{}:{}", action.plugin, action.id);
        let mut overrides = self.config.action_overrides.clone();
        overrides.entry(key).or_default().rank = Some(new_rank);
        let value = match serde_json::to_value(&overrides) {
            Ok(val) => val,
            Err(error) => {
                return self.trouble(
                    Problem::new("Cannot reorder action").because(error),
                    window,
                    cx,
                );
            }
        };
        self.set("action_overrides", &value, window, cx);
        self.refresh_action_menu(cx);
    }

    /// Run the unsaved action from the editor once against the selected item.
    pub fn try_editor_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (draft, item) = match &self.overlay {
            Some(Overlay::Actions(menu)) => match &menu.editor {
                Some(editor) => (
                    editor.draft("preview".to_string(), cx),
                    Arc::clone(&menu.item),
                ),
                None => return,
            },
            _ => return,
        };
        match draft.effect(&item) {
            Some(effect) => {
                if let Some(Overlay::Actions(menu)) = &mut self.overlay {
                    if let Some(editor) = &mut menu.editor {
                        editor.problem = None;
                    }
                }
                self.perform(effect, window, cx);
                let name = if draft.label.is_empty() {
                    "action".to_string()
                } else {
                    draft.label
                };
                self.say(format!("Tried {name}"), window, cx);
            }
            None => {
                if let Some(Overlay::Actions(menu)) = &mut self.overlay {
                    if let Some(editor) = &mut menu.editor {
                        editor.problem = Some(
                            "Enter a command or address (or a placeholder that this item has)"
                                .to_string(),
                        );
                    }
                }
                cx.notify();
            }
        }
    }

    /// Save the action being edited into `config.toml` and return to the menu.
    pub(crate) fn save_editor_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (editing_id, draft, new_key) = match &self.overlay {
            Some(Overlay::Actions(menu)) => match &menu.editor {
                Some(editor) => {
                    let id = editor.editing_id.clone().unwrap_or_else(|| {
                        unique_id(&editor.label.read(cx).value(), &self.config.actions)
                    });
                    (
                        editor.editing_id.clone(),
                        editor.draft(id, cx),
                        editor.key.clone(),
                    )
                }
                None => return,
            },
            _ => return,
        };
        if draft.label.is_empty() {
            return self.set_editor_problem("Give the action a name", cx);
        }
        if draft.open.is_none() && draft.run.is_empty() {
            return self.set_editor_problem("Give a program to run or an address to open", cx);
        }

        let mut actions = self.config.actions.clone();
        if let Some(old_id) = &editing_id {
            if let Some(slot) = actions.iter_mut().find(|action| action.id == *old_id) {
                *slot = draft.clone();
            } else {
                actions.push(draft.clone());
            }
        } else {
            actions.push(draft.clone());
        }

        let mut keys = self.config.keys.clone();
        keys.retain(|_, target| *target != draft.id);
        if let Some(chord) = new_key {
            keys.insert(chord, draft.id.clone());
        }

        if let Err(problem) = self.write_actions_and_keys(&actions, &keys) {
            return self.set_editor_problem(&problem.title, cx);
        }
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            menu.editor = None;
            menu.text.clear();
        }
        self.refresh_action_menu(cx);
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            if let Some(pos) = menu.shown.iter().position(|&idx| {
                matches!(
                    &menu.entries[idx],
                    ActionEntry::Action { action, .. } if action.id == draft.id
                )
            }) {
                menu.at = pos;
            }
        }
        self.apply_focus(window, cx);
    }

    /// Delete the user action currently open in the editor.
    pub(crate) fn delete_editor_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(old_id) = (match &self.overlay {
            Some(Overlay::Actions(menu)) => menu.editor.as_ref().and_then(|e| e.editing_id.clone()),
            _ => None,
        }) else {
            return;
        };
        let mut actions = self.config.actions.clone();
        actions.retain(|action| action.id != old_id);
        let mut keys = self.config.keys.clone();
        keys.retain(|_, target| *target != old_id);
        if let Err(problem) = self.write_actions_and_keys(&actions, &keys) {
            return self.set_editor_problem(&problem.title, cx);
        }
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            menu.editor = None;
            menu.text.clear();
        }
        self.refresh_action_menu(cx);
        self.apply_focus(window, cx);
    }

    fn write_actions_and_keys(
        &self,
        actions: &[UserAction],
        keys: &std::collections::BTreeMap<String, String>,
    ) -> Result<(), Problem> {
        let text = self
            .host
            .world()
            .read(Place::Config, FILE)?
            .unwrap_or_default();
        let mut doc = edit::toml_to_json(&text)?;
        let Some(root) = doc.as_object_mut() else {
            return Err(Problem::new("The config file must be a table"));
        };
        if actions.is_empty() {
            root.remove("actions");
        } else {
            root.insert(
                "actions".to_string(),
                serde_json::to_value(actions)
                    .map_err(|error| Problem::new("Cannot serialize actions").because(error))?,
            );
        }
        if keys.is_empty() {
            root.remove("keys");
        } else {
            root.insert("keys".to_string(), json!(keys));
        }
        let updated = edit::apply_values(&text, &doc)?;
        self.host.write_config(&updated)
    }

    fn set_editor_problem(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            if let Some(editor) = &mut menu.editor {
                editor.problem = Some(text.to_string());
            }
        }
        cx.notify();
    }

    fn insert_editor_var(&mut self, var: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Actions(menu)) = &mut self.overlay else {
            return;
        };
        let Some(editor) = &mut menu.editor else {
            return;
        };
        let cmd = editor.command.clone();
        let current = cmd.read(cx).value().to_string();
        let next = if editor.is_url || current.is_empty() || current.ends_with([' ', '/', '=', '{'])
        {
            format!("{current}{var}")
        } else {
            format!("{current} {var}")
        };
        editor.focus = EditorFocus::Command;
        cmd.update(cx, |input, cx| {
            input.set_value(next, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    /// Handle keys inside `Overlay::Actions`. Returns `true` if handled.
    pub(crate) fn action_menu_key(
        &mut self,
        command: Option<Command>,
        keystroke: &Keystroke,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Overlay::Actions(menu)) = &mut self.overlay else {
            return false;
        };
        if let Some(editor) = &mut menu.editor {
            if editor.recording_key {
                if chord.key == "escape" && chord.mods == Mods::default() {
                    editor.recording_key = false;
                } else if !is_modifier_only(&chord.key) {
                    editor.key = Some(chord.to_string());
                    editor.recording_key = false;
                }
                self.apply_focus(window, cx);
                cx.notify();
                return true;
            }
            let plain = chord.mods == Mods::default();
            match (command, chord.key.as_str()) {
                (Some(Command::Back), _) => {
                    menu.editor = None;
                    self.apply_focus(window, cx);
                    cx.notify();
                    return true;
                }
                (Some(Command::Confirm), _) if plain => {
                    self.save_editor_action(window, cx);
                    return true;
                }
                (_, "tab") if plain => {
                    editor.focus = match editor.focus {
                        EditorFocus::Label => EditorFocus::Command,
                        EditorFocus::Command => EditorFocus::When,
                        EditorFocus::When => EditorFocus::Label,
                    };
                    self.apply_focus(window, cx);
                    cx.notify();
                    return true;
                }
                (_, "tab") if chord.mods.shift => {
                    editor.focus = match editor.focus {
                        EditorFocus::Label => EditorFocus::When,
                        EditorFocus::Command => EditorFocus::Label,
                        EditorFocus::When => EditorFocus::Command,
                    };
                    self.apply_focus(window, cx);
                    cx.notify();
                    return true;
                }
                _ => return false,
            }
        }

        // Action list mode.
        let by = match (command, chord.key.as_str()) {
            (Some(Command::MenuUp), _) => -1,
            (Some(Command::MenuDown), _) => 1,
            _ => 0,
        };
        if command == Some(Command::Back) {
            if !menu.text.is_empty() {
                menu.text.clear();
                menu.filter();
                cx.notify();
            } else {
                self.close(window, cx);
            }
            return true;
        }
        if command == Some(Command::EditEntry) {
            let user_id = match menu.selected_entry() {
                Some(ActionEntry::Action { action, .. }) if action.plugin == user::ID => {
                    Some(action.id.clone())
                }
                _ => None,
            };
            if let Some(id) = user_id {
                self.edit_user_action(&id, window, cx);
            } else {
                self.say("Only your own actions can be edited here", window, cx);
            }
            return true;
        }
        let count = menu.shown.len();
        if by != 0 && count > 0 {
            menu.at = (menu.at as isize + by).rem_euclid(count as isize) as usize;
            self.overlay_scroll.scroll_to_item(menu.at);
        } else if command == Some(Command::MenuPick) {
            let at = menu.at;
            self.pick_action_at(at, window, cx);
            return true;
        } else if chord.key == "backspace" {
            menu.text.pop();
            menu.filter();
        } else if keys::types(keystroke) {
            menu.text
                .push_str(keystroke.key_char.as_deref().unwrap_or_default());
            menu.filter();
            self.overlay_scroll.scroll_to_item(0);
        }
        cx.notify();
        true
    }

    // ---------------------------------------------------------------- draw

    pub(crate) fn action_menu_card(
        &self,
        menu: &ActionMenu,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(editor) = &menu.editor {
            return self.action_editor_card(menu, editor, ui, cx);
        }
        let palette = ui.palette;
        let show_search = menu.entries.len() > 6 || !menu.text.is_empty();
        let rows = menu
            .shown
            .iter()
            .enumerate()
            .map(|(visible_idx, &entry_idx)| {
                self.action_menu_row(
                    visible_idx,
                    &menu.entries[entry_idx],
                    visible_idx == menu.at,
                    ui,
                    cx,
                )
            })
            .collect::<Vec<_>>();

        Dialog::new(menu.title.clone(), 36.)
            .note("⌘E edit · + add")
            .child(div().when(show_search, |line| {
                line.flex_none()
                    .px(rems(0.8))
                    .h(rems(2.))
                    .flex()
                    .items_center()
                    .gap(rems(0.4))
                    .border_b_1()
                    .border_color(palette.hairline)
                    .child(glyph("\u{f002}", ui).text_color(palette.muted))
                    .child(if menu.text.is_empty() {
                        div().text_color(palette.muted).child("Type to find")
                    } else {
                        div().child(format!("{}▏", menu.text))
                    })
            }))
            .child(
                div()
                    .id("action-menu")
                    .flex_1()
                    .min_h_0()
                    .max_h(rems(ui.size.row * 14.5))
                    .overflow_y_scroll()
                    .track_scroll(&self.overlay_scroll)
                    .py(rems(0.3))
                    .children(rows),
            )
            .into_any_element()
    }

    fn action_menu_row(
        &self,
        index: usize,
        entry: &ActionEntry,
        selected: bool,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let quiet = if selected {
            palette.select_ink.opacity(0.85)
        } else {
            palette.muted
        };
        match entry {
            ActionEntry::Action { action, hidden } => {
                let is_user = action.plugin == user::ID;
                let does = Does::from(action.clone());
                let key = ui.key(&does);
                let action_id = action.id.clone();
                let action_move = action.clone();
                let action_hide = action.clone();
                let hidden_flag = *hidden;
                let row_controls = div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.1))
                    .when(!selected && !*hidden, |controls| {
                        controls
                            .invisible()
                            .group_hover("action-row", |style| style.visible())
                    })
                    .when(is_user, |r| {
                        r.child(
                            div()
                                .id(("edit-action", index))
                                .px(rems(0.25))
                                .rounded(palette.corner())
                                .font_family(MONO)
                                .text_size(rems(ui.size.small))
                                .text_color(quiet)
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |style| {
                                    style.bg(palette.accent).text_color(palette.accent_ink)
                                })
                                .tooltip(tip("Edit action", Some(Command::EditEntry.into())))
                                .child("\u{f044}")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.edit_user_action(&action_id, window, cx);
                                })),
                        )
                    })
                    .when(!is_user && !*hidden, |r| {
                        r.child(
                            div()
                                .id(("up-action", index))
                                .px(rems(0.25))
                                .rounded(palette.corner())
                                .font_family(MONO)
                                .text_size(rems(ui.size.small))
                                .text_color(quiet)
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |style| {
                                    style.bg(palette.accent).text_color(palette.accent_ink)
                                })
                                .tooltip(tip("Move up", None))
                                .child("\u{f062}")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.move_plugin_action_up(&action_move, window, cx);
                                })),
                        )
                    })
                    .when(!is_user, |r| {
                        r.child(
                            div()
                                .id(("hide-action", index))
                                .px(rems(0.25))
                                .rounded(palette.corner())
                                .font_family(MONO)
                                .text_size(rems(ui.size.small))
                                .text_color(quiet)
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |style| {
                                    style.bg(palette.accent).text_color(palette.accent_ink)
                                })
                                .tooltip(tip(
                                    if hidden_flag {
                                        "Show again"
                                    } else {
                                        "Hide action"
                                    },
                                    None,
                                ))
                                .child(if hidden_flag { "\u{f06e}" } else { "\u{f070}" })
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.toggle_hide_plugin_action(
                                        &action_hide,
                                        !hidden_flag,
                                        window,
                                        cx,
                                    );
                                })),
                        )
                    });
                row(("action-row", index), selected, true, ui)
                    .group("action-row")
                    .px(rems(0.8))
                    .when(*hidden, |r| r.opacity(0.6))
                    .child(match &action.icon {
                        Some(own) => icon(own, &action.label, ui).text_color(quiet),
                        None => glyph("\u{f0e7}", ui).text_color(quiet),
                    })
                    .child(div().flex_none().child(action.label.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(ui.size.small))
                            .text_color(quiet)
                            .child(if *hidden {
                                "hidden".to_string()
                            } else if is_user {
                                "yours".to_string()
                            } else {
                                String::new()
                            }),
                    )
                    .children(key.as_ref().map(|chord| keycap(chord, ui.lit(chord), ui)))
                    .child(row_controls)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.pick_action_at(index, window, cx);
                    }))
                    .into_any_element()
            }
            ActionEntry::ToggleHidden(count) => row(("action-hidden", index), selected, true, ui)
                .px(rems(0.8))
                .text_color(quiet)
                .child(glyph("\u{f070}", ui).text_color(quiet))
                .child(
                    div()
                        .text_size(rems(ui.size.small))
                        .child(format!("Hidden actions ({count})")),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.pick_action_at(index, window, cx);
                }))
                .into_any_element(),
            ActionEntry::Add => row(("action-add", index), selected, true, ui)
                .px(rems(0.8))
                .when(index > 0, |r| r.border_t_1().border_color(palette.hairline))
                .when(!selected, |r| r.text_color(palette.muted))
                .child(glyph("\u{f067}", ui).text_color(quiet))
                .child("Add an action")
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.pick_action_at(index, window, cx);
                }))
                .into_any_element(),
        }
    }

    fn action_editor_card(
        &self,
        menu: &ActionMenu,
        editor: &ActionEditor,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let title = if editor.editing_id.is_some() {
            "Edit action"
        } else {
            "New action"
        };
        let catalog = self.host.catalog();
        let total = catalog.entries.len();
        let when_text = editor.when.read(cx).value().to_string();
        let matches = rule_count(&catalog, when_text.trim(), self.host.world().now());
        let match_hint = if when_text.trim().is_empty() {
            format!("Applies to all {total} items")
        } else {
            format!("Matches {matches} of {total} items")
        };

        // Icon picker row.
        let icons =
            div()
                .flex()
                .flex_wrap()
                .gap(rems(0.25))
                .children(ICONS.iter().enumerate().map(|(index, (glyph_str, name))| {
                    let on = editor.icon == *glyph_str;
                    let picked = (*glyph_str).to_string();
                    div()
                        .id(("icon-pick", index))
                        .size(rems(1.7))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(palette.corner())
                        .border_1()
                        .cursor(CursorStyle::PointingHand)
                        .tooltip(tip(*name, None))
                        .map(|cell| {
                            if on {
                                cell.bg(palette.select)
                                    .border_color(palette.accent)
                                    .text_color(palette.select_ink)
                            } else {
                                cell.bg(palette.surface)
                                    .border_color(palette.hairline)
                                    .text_color(palette.muted)
                                    .hover(move |style| {
                                        style.bg(palette.raised).text_color(palette.ink)
                                    })
                            }
                        })
                        .child(glyph(*glyph_str, ui))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                                if let Some(editor) = &mut menu.editor {
                                    editor.icon = picked.clone();
                                }
                            }
                            cx.notify();
                        }))
                }));

        // Variable chips (`{path}`, `{name}`, ..., plus item facts).
        let mut vars: Vec<String> = BASE_VARS.iter().map(|s| (*s).to_string()).collect();
        for key in menu.item.facts.keys().take(4) {
            let token = format!("{{{key}}}");
            if !vars.contains(&token) {
                vars.push(token);
            }
        }
        let var_chips =
            div()
                .flex()
                .flex_wrap()
                .gap(rems(0.25))
                .children(vars.into_iter().enumerate().map(|(index, var)| {
                    let insert = var.clone();
                    div()
                        .id(("var-chip", index))
                        .px(rems(0.35))
                        .py(rems(0.1))
                        .rounded(palette.corner())
                        .bg(palette.raised)
                        .border_1()
                        .border_color(palette.hairline)
                        .font_family(MONO)
                        .text_size(rems(ui.size.small))
                        .text_color(palette.muted)
                        .cursor(CursorStyle::PointingHand)
                        .hover(move |style| {
                            style.border_color(palette.accent).text_color(palette.ink)
                        })
                        .child(var)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.insert_editor_var(&insert, window, cx);
                        }))
                }));

        let this = cx.weak_entity();
        let kind_toggle = segments(
            200,
            &[
                ("run".to_string(), "Program".to_string()),
                ("open".to_string(), "Address".to_string()),
            ],
            if editor.is_url { "open" } else { "run" },
            ui,
            move |_, window, cx| {
                let _ = this.update(cx, |this, cx| {
                    if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                        if let Some(editor) = &mut menu.editor {
                            editor.is_url = !editor.is_url;
                            let placeholder = if editor.is_url {
                                "https://example.com/{name}"
                            } else {
                                "code {path}"
                            };
                            editor.command.update(cx, |input, cx| {
                                input.set_placeholder(placeholder, window, cx);
                            });
                        }
                    }
                    cx.notify();
                });
            },
        );

        let this_term = cx.weak_entity();
        let terminal_toggle = segments(
            201,
            &[
                ("false".to_string(), "Background".to_string()),
                ("true".to_string(), "Terminal".to_string()),
            ],
            if editor.terminal { "true" } else { "false" },
            ui,
            move |_, _, cx| {
                let _ = this_term.update(cx, |this, cx| {
                    if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                        if let Some(editor) = &mut menu.editor {
                            editor.terminal = !editor.terminal;
                        }
                    }
                    cx.notify();
                });
            },
        );

        let recorded_chord = editor.key.as_deref().and_then(|s| s.parse::<Chord>().ok());
        let key_row = div()
            .flex()
            .items_center()
            .gap(rems(0.5))
            .child(
                div()
                    .id("record-key")
                    .h(rems(1.7))
                    .px(rems(0.6))
                    .flex()
                    .items_center()
                    .gap(rems(0.4))
                    .rounded(palette.corner())
                    .border_1()
                    .border_color(if editor.recording_key {
                        palette.accent
                    } else {
                        palette.line
                    })
                    .bg(if editor.recording_key {
                        palette.select
                    } else {
                        palette.surface
                    })
                    .text_size(rems(ui.size.small + 0.04))
                    .cursor(CursorStyle::PointingHand)
                    .child(if editor.recording_key {
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child("Press a key…")
                            .into_any_element()
                    } else if let Some(chord) = &recorded_chord {
                        keycap(chord, false, ui).into_any_element()
                    } else {
                        div()
                            .text_color(palette.muted)
                            .child("Record shortcut")
                            .into_any_element()
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                            if let Some(editor) = &mut menu.editor {
                                editor.recording_key = !editor.recording_key;
                            }
                        }
                        this.apply_focus(window, cx);
                        cx.notify();
                    })),
            )
            .when(editor.key.is_some(), |row| {
                row.child(
                    Button::new("clear-key", "Clear", Kind::Plain).on_click(cx.listener(
                        |this, _, _, cx| {
                            if let Some(Overlay::Actions(menu)) = &mut this.overlay {
                                if let Some(editor) = &mut menu.editor {
                                    editor.key = None;
                                    editor.recording_key = false;
                                }
                            }
                            cx.notify();
                        },
                    )),
                )
            });

        let is_editing = editor.editing_id.is_some();
        Dialog::new(title, 42.)
            .note(menu.title.clone())
            .child(
                div()
                    .id("action-editor")
                    .flex_shrink(1.)
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(rems(0.9))
                    .flex()
                    .flex_col()
                    .gap(rems(0.7))
                    .child(field(
                        Field {
                            label: "Name".into(),
                            required: true,
                            active: editor.focus == EditorFocus::Label,
                            ..Field::default()
                        },
                        input(&editor.label).into_any_element(),
                        true,
                        ui,
                    ))
                    .child(field(
                        Field {
                            label: "Icon".into(),
                            ..Field::default()
                        },
                        icons.into_any_element(),
                        false,
                        ui,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(rems(0.6))
                            .child(kind_toggle)
                            .when(!editor.is_url, |row| row.child(terminal_toggle)),
                    )
                    .child(
                        field(
                            Field {
                                label: if editor.is_url { "Address" } else { "Command" }.into(),
                                required: true,
                                active: editor.focus == EditorFocus::Command,
                                ..Field::default()
                            },
                            input(&editor.command).into_any_element(),
                            true,
                            ui,
                        )
                        .child(var_chips),
                    )
                    .child(field(
                        Field {
                            label: "Where it applies".into(),
                            hint: match_hint.into(),
                            active: editor.focus == EditorFocus::When,
                            ..Field::default()
                        },
                        input(&editor.when).into_any_element(),
                        true,
                        ui,
                    ))
                    .child(field(
                        Field {
                            label: "Shortcut".into(),
                            ..Field::default()
                        },
                        key_row.into_any_element(),
                        false,
                        ui,
                    ))
                    .children(editor.problem.as_ref().map(|problem| {
                        div()
                            .px(rems(0.5))
                            .py(rems(0.3))
                            .rounded(palette.corner())
                            .bg(palette.error)
                            .text_color(palette.error_ink)
                            .text_size(rems(ui.size.small))
                            .child(problem.clone())
                    })),
            )
            .footer(
                Button::new("try-action", "Try it", Kind::Plain)
                    .icon(sign("\u{f04b}"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.try_editor_action(window, cx)),
                    ),
            )
            .footer(div().when(is_editing, |slot| {
                slot.child(
                    Button::new("delete-action", "Delete", Kind::Danger).on_click(
                        cx.listener(|this, _, window, cx| this.delete_editor_action(window, cx)),
                    ),
                )
            }))
            .footer(div().flex_1())
            .footer(
                Button::of(Command::Back, Kind::Plain)
                    .label("Back")
                    .icon(None),
            )
            .footer(
                Button::of(Command::Confirm, Kind::Primary)
                    .label("Save")
                    .icon(None)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.save_editor_action(window, cx)),
                    ),
            )
            .into_any_element()
    }
}

fn is_modifier_only(key: &str) -> bool {
    matches!(
        key,
        "shift" | "control" | "ctrl" | "alt" | "option" | "cmd" | "super" | "meta" | "platform"
    )
}

fn unique_id(label: &str, existing: &[UserAction]) -> String {
    let base: String = label
        .to_lowercase()
        .chars()
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
        .collect();
    let base = base.trim_matches('-').to_string();
    let base = if base.is_empty() {
        "action".to_string()
    } else {
        base
    };
    if !existing.iter().any(|action| action.id == base) {
        return base;
    }
    for n in 2..1000 {
        let candidate = format!("{base}-{n}");
        if !existing.iter().any(|action| action.id == candidate) {
            return candidate;
        }
    }
    format!("{base}-new")
}

/// Split a shell-like command line into program and arguments, keeping quoted
/// parts together.
pub fn split_args(text: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in text.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.contains(char::is_whitespace) {
                format!("\"{arg}\"")
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_joins_command_args() {
        let args = split_args(r#"open -a "Visual Studio Code" {path}"#);
        assert_eq!(args, ["open", "-a", "Visual Studio Code", "{path}"]);
        assert_eq!(join_args(&args), r#"open -a "Visual Studio Code" {path}"#);
    }

    #[test]
    fn unique_id_avoids_collisions() {
        let existing = vec![UserAction {
            id: "open-term".to_string(),
            ..UserAction::default()
        }];
        assert_eq!(unique_id("Open Term", &existing), "open-term-2");
        assert_eq!(unique_id("Run Tests", &existing), "run-tests");
    }
}
