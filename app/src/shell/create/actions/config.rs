//! Saving user actions, their shortcuts, and plugin action overrides to
//! `config.toml` while preserving comments and formatting.

use super::ActionEntry;
use crate::shell::{Overlay, Shell};
use gpui::{Context, Window};
use navgator_core::{config::UserAction, plugin::Action, problem::Problem};
use serde_json::{json, Value};
use std::collections::BTreeMap;

impl Shell {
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
        self.set(
            "Actions in the menu",
            "action_overrides",
            &path_val,
            window,
            cx,
        );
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
        self.set(
            "Order of the actions",
            "action_overrides",
            &value,
            window,
            cx,
        );
        self.refresh_action_menu(cx);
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
        keys: &BTreeMap<String, String>,
    ) -> Result<(), Problem> {
        let bad = |error| Problem::new("Cannot save the action").because(error);
        let actions = serde_json::to_value(actions).map_err(bad)?;
        self.edits.change("Your actions", |config| {
            for (part, value) in [("actions", actions), ("keys", json!(keys))] {
                let empty = value.as_array().is_some_and(Vec::is_empty)
                    || value.as_object().is_some_and(serde_json::Map::is_empty);
                match empty {
                    true => config.remove(part),
                    false => config.insert(part.to_string(), value),
                };
            }
        })
    }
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
    // `Some` once an argument began, so that "" counts as an empty one.
    let mut current: Option<String> = None;
    let mut quote: Option<char> = None;
    for ch in text.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => current.get_or_insert_default().push(ch),
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
                current.get_or_insert_default();
            }
            None if ch.is_whitespace() => args.extend(current.take()),
            None => current.get_or_insert_default().push(ch),
        }
    }
    args.extend(current);
    args
}

/// The text that [`split_args`] reads back as the same arguments.
pub(super) fn join_args(args: &[String]) -> String {
    let quoted = |arg: &String| {
        let plain = !arg.contains(|ch: char| ch.is_whitespace() || ch == '"' || ch == '\'');
        if plain && !arg.is_empty() {
            arg.clone()
        } else if !arg.contains('"') {
            format!("\"{arg}\"")
        } else {
            // A single quote inside gets double quotes of its own.
            format!("'{}'", arg.replace('\'', "'\"'\"'"))
        }
    };
    args.iter().map(quoted).collect::<Vec<_>>().join(" ")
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
    fn every_command_survives_the_editor() {
        for args in [
            vec![
                "zsh",
                "-c",
                r#"exec "$HOME/bin/open" "$1""#,
                "open",
                "{path}",
            ],
            vec!["say", "it's", r#"both ' and ""#, "", "two\nlines"],
        ] {
            let args = args.into_iter().map(str::to_string).collect::<Vec<_>>();
            assert_eq!(split_args(&join_args(&args)), args);
        }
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
