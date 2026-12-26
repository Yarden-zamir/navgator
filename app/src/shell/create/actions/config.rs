//! Hides and moves the actions of plugins, which is a setting.

use super::ActionEntry;
use crate::shell::{Overlay, Shell};
use gpui::{Context, Window};
use navgator_core::{plugin::Action, problem::Problem};
use serde_json::Value;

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
}
