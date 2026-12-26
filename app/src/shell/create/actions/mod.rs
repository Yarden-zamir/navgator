//! The action menu with "+ Add an action", in-place action editor (Cmd+E),
//! "Try it", and hiding / moving up plugin actions.

mod config;
mod draw;
mod editor;

use crate::{
    keys,
    shell::{Overlay, Shell},
};
use gpui::{Context, Entity, Keystroke, SharedString, Subscription, Window};
use gpui_component::input::InputState;
use navgator_core::{
    command::{Chord, Command, Mods},
    config::UserAction,
    item::Item,
    plugin::Action,
    user,
};
use std::sync::Arc;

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
            (config::split_args(&raw), None)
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

    pub(super) fn refresh_action_menu(&mut self, cx: &mut Context<Self>) {
        let (item, show_hidden) = match &self.overlay {
            Some(Overlay::Actions(menu)) => (Arc::clone(&menu.item), menu.show_hidden),
            _ => return,
        };
        let entries = self.build_action_entries(&item, show_hidden);
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            menu.entries = entries;
            menu.filter();
        }
        // The menu keeps its item while the list can go on to another one.
        if self.target.as_ref().is_some_and(|now| now.id == item.id) {
            self.actions = self.host.actions(&item);
            let actions = self.actions.clone();
            self.list.update(cx, |list, _| list.actions = actions);
        }
        cx.notify();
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
}

fn is_modifier_only(key: &str) -> bool {
    matches!(
        key,
        "shift" | "control" | "ctrl" | "alt" | "option" | "cmd" | "super" | "meta" | "platform"
    )
}
