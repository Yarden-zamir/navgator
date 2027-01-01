//! What loads and then does nothing, or more than anybody means. The app works
//! with it, so this only warns.

// spec: docs/specs/settings.md

use super::Config;
use crate::{command::Chord, theme::Themes};

impl Config {
    /// One line for each thing that is wrong. `plugins` are the ids of all that
    /// there are.
    pub fn doubts(&self, plugins: &[String], themes: &Themes) -> Vec<String> {
        let mut all = Vec::new();
        let deaf = |key: &str| match key.parse::<Chord>() {
            Ok(chord) => chord.deaf().map(str::to_string),
            Err(error) => Some(error),
        };
        let hotkey = &self.app.hotkey;
        if !matches!(hotkey.as_str(), "off" | "none" | "") {
            all.extend(deaf(hotkey).map(|why| format!("app.hotkey {hotkey:?}: {why}")));
        }
        for key in self.shortcuts.keys() {
            all.extend(deaf(key).map(|why| format!("shortcuts {key:?}: {why}")));
        }
        all.extend(themes.lacks(&self.look.theme).map(|problem| format!("look.theme: {problem}")));
        for source in &self.sources {
            if !plugins.contains(&source.plugin) {
                all.push(format!("sources: there is no plugin {:?}", source.plugin));
            }
        }
        if self.preview.remembers().is_some_and(|seconds| seconds < 0) {
            let time = &self.preview.remember;
            all.push(format!("preview.remember {time:?} is a time before now"));
        }
        for (at, rule) in self.rules.iter().enumerate() {
            if rule.when.text().trim().is_empty() && rule.hide == Some(true) {
                all.push(format!("rule {} has no search, so it hides everything", at + 1));
            }
        }
        all
    }
}
