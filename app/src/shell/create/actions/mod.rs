//! The action menu with "+ Add an action", the editor of an action in its
//! place (Cmd+E), and hiding and moving up what plugins bring.

mod config;
mod draw;

use crate::{
    keys,
    shell::{
        settings::{Edit, Editor, EditorEvent, SettingsEvent},
        Overlay, Shell,
    },
};
use gpui::{
    prelude::*, App, Context, Entity, Keystroke, ScrollHandle, SharedString, Subscription, Window,
};
use gpui_component::input::InputState;
use navgator_core::{
    command::{Chord, Command},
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

pub struct ActionMenu {
    pub title: SharedString,
    pub item: Arc<Item>,
    pub entries: Vec<ActionEntry>,
    pub show_hidden: bool,
    pub text: String,
    pub shown: Vec<usize>,
    pub at: usize,
    pub editor: Option<Entity<Editor>>,
    /// Of the editor.
    scroll: ScrollHandle,
    _editor: Option<Subscription>,
}

impl ActionEntry {
    /// The plugin and the id of an action. The other rows have none.
    fn id(&self) -> Option<(String, String)> {
        match self {
            Self::Action { action, .. } => Some((action.plugin.clone(), action.id.clone())),
            _ => None,
        }
    }
}

impl ActionMenu {
    pub fn input(&self, cx: &App) -> Option<Entity<InputState>> {
        self.editor.as_ref()?.read(cx).input()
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

    /// The rows on the screen. Those that are no action have no name.
    pub fn describe(&self) -> Vec<String> {
        let rows = self.shown.iter().map(|at| match &self.entries[*at] {
            ActionEntry::Action { action, .. } => action.label.clone(),
            _ => "-".to_string(),
        });
        rows.collect()
    }

    /// The row of an own action.
    fn select(&mut self, id: &str) {
        let is = |entry: &ActionEntry| {
            matches!(entry, ActionEntry::Action { action, .. }
                if action.plugin == user::ID && action.id == id)
        };
        let row = self.shown.iter().position(|&at| is(&self.entries[at]));
        self.at = row.unwrap_or(self.at);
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
        let above =
            self.host.catalog().get(&target.id).and_then(|entry| entry.item.above.last().cloned());
        let title = match above {
            Some(above) => format!("{above} / {}", target.name),
            None => target.name.clone(),
        };
        // The files of its project can say something else by now.
        self.host.learn(&target);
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
            scroll: ScrollHandle::new(),
            _editor: None,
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

    /// A plugin knows more. With `below`, it goes to the end, also after what
    /// belongs there, because the user may be about to press a row.
    pub(in crate::shell) fn more_in_action_menu(&mut self, below: bool, cx: &mut Context<Self>) {
        let (item, show_hidden) = match &self.overlay {
            Some(Overlay::Actions(menu)) => (Arc::clone(&menu.item), menu.show_hidden),
            _ => return,
        };
        let mut entries = self.build_action_entries(&item, show_hidden);
        let Some(Overlay::Actions(menu)) = &mut self.overlay else {
            return;
        };
        if below {
            let known = menu.entries.iter().map(ActionEntry::id).collect::<Vec<_>>();
            entries.retain(|entry| !known.contains(&entry.id()));
            menu.entries.append(&mut entries);
        } else {
            menu.entries = entries;
        }
        menu.filter();
        cx.notify();
    }

    pub(in crate::shell) fn refresh_action_menu(&mut self, cx: &mut Context<Self>) {
        let (item, show_hidden) = match &self.overlay {
            Some(Overlay::Actions(menu)) => (Arc::clone(&menu.item), menu.show_hidden),
            _ => return,
        };
        let entries = self.build_action_entries(&item, show_hidden);
        if let Some(Overlay::Actions(menu)) = &mut self.overlay {
            let had = menu.selected_entry().and_then(ActionEntry::id);
            menu.entries = entries;
            menu.filter();
            // The user stays on the action that they are on.
            let at = |at: &usize| menu.entries[*at].id() == had;
            if let Some(row) = had.as_ref().and_then(|_| menu.shown.iter().position(at)) {
                menu.at = row;
            }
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

    /// The editor in the place of the menu, for the action with this id or for a
    /// new one.
    pub(crate) fn open_action_editor(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let edit = Edit::action(&self.host.config(), id);
        let (host, edits) = (Arc::clone(&self.host), self.edits.clone());
        let Some(Overlay::Actions(menu)) = &mut self.overlay else {
            return;
        };
        let (item, scroll) = (Some(Arc::clone(&menu.item)), menu.scroll.clone());
        let editor = cx.new(|cx| Editor::new(host, edits, edit, item, scroll, window, cx));
        // They stand in the footer of the dialog.
        editor.update(cx, |editor, _| editor.has_buttons = false);
        menu._editor = Some(cx.subscribe_in(&editor, window, Self::on_action_editor));
        menu.editor = Some(editor);
        self.apply_focus(window, cx);
        cx.notify();
    }

    fn on_action_editor(
        &mut self,
        _: &Entity<Editor>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Overlay::Actions(menu)) = &mut self.overlay else {
            return;
        };
        match event {
            EditorEvent::Saved(_) | EditorEvent::Removed => {
                menu.editor = None;
                menu.text.clear();
                self.refresh_action_menu(cx);
                if let (EditorEvent::Saved(id), Some(Overlay::Actions(menu))) =
                    (event, &mut self.overlay)
                {
                    menu.select(id);
                }
            }
            EditorEvent::Closed => menu.editor = None,
            EditorEvent::Tell(SettingsEvent::Do(effect)) => {
                self.perform(effect.clone(), window, cx);
            }
            EditorEvent::Tell(SettingsEvent::Say(text)) => self.say(text.clone(), window, cx),
            // An action leads nowhere else.
            EditorEvent::Focus | EditorEvent::Tell(_) | EditorEvent::Sources => {}
        }
        self.apply_focus(window, cx);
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
                self.open_action_editor(Some(&id), window, cx);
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
            menu.text.push_str(keystroke.key_char.as_deref().unwrap_or_default());
            menu.filter();
            self.overlay_scroll.scroll_to_item(0);
        }
        cx.notify();
        true
    }
}
