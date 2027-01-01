//! Where something of the settings stands: a file, and a place in it.

// spec: docs/specs/settings.md

use super::{
    parts::{Entry, Row},
    SettingsEvent,
};
use navgator_core::{
    command::Bound, config::FILE, edit::line_of, host::Host, plugin::Effect, theme, world::Place,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    /// A part of the config, such as `rules`, `3`.
    Config(Vec<String>),
    /// Another file of ours.
    File(String),
    /// The manifest of a plugin in this folder.
    Manifest(String),
}

/// What the page has beside the config.
const NO_SETTING: [&str; 9] = [
    "app.login",
    "app.cache",
    "app.sites",
    "list.sources",
    "list.rules",
    "actions.keys",
    "keys.find",
    "found.more",
    "found.clear",
];

impl Spot {
    pub fn config<const N: usize>(path: [&str; N]) -> Self {
        Self::Config(path.map(str::to_string).to_vec())
    }

    /// What a row is about. `None` for what no file says.
    pub(super) fn of(row: &Row, host: &Host) -> Option<Self> {
        if let Some(Entry { list, at, .. }) = &row.entry {
            return Some(Self::config([list, &at.to_string()]));
        }
        let config = host.config();
        let key = row.key.strip_prefix("yours:").unwrap_or(&row.key);
        Some(match key.split_once(':') {
            Some(("theme", id)) => Self::File(theme::file(id)),
            Some(("plugin", id)) => Self::plugin(id, host),
            Some(("shortcut", key)) => Self::config(["shortcuts", key]),
            Some(("layout", at)) => Self::config(["preview", "layouts", at]),
            Some(("tab", _)) => Self::config(["preview", "off"]),
            Some(("key", id)) => {
                let bound = Bound::from(id.strip_prefix("action/").unwrap_or(id));
                let mut all = config.keys.iter();
                let key = all.find(|(_, name)| Bound::from(name.as_str()) == bound);
                // Without one, it has the built-in keys.
                Self::config(["keys", key.map_or(id, |(key, _)| key)])
            }
            Some(_) => return None,
            None if key == "look.theme" && !theme::is_builtin(&config.look.theme) => {
                Self::File(theme::file(&config.look.theme))
            }
            None if matches!(key, "app.config" | "found.file") => Self::config([]),
            None if NO_SETTING.contains(&key) || key == "lookup" => return None,
            None => Self::Config(key.split('.').map(str::to_string).collect()),
        })
    }

    /// One in a folder is its manifest; of the others, the config has the
    /// settings.
    pub fn plugin(id: &str, host: &Host) -> Self {
        host.plugin_folder(id).map_or_else(|| Self::config(["plugins", id]), Self::Manifest)
    }

    /// Open it, and say so when the file leaves it out.
    pub fn open(&self, host: &std::sync::Arc<Host>) -> Vec<SettingsEvent> {
        let world = host.world();
        let edit = |path, line| vec![SettingsEvent::Do(Effect::Edit { path, line })];
        let (name, parts) = match self {
            Self::Manifest(folder) => return edit(format!("{folder}/plugin.toml"), None),
            Self::File(name) => (name.as_str(), &[][..]),
            Self::Config(parts) => (FILE, &parts[..]),
        };
        let Some(path) = world.path(Place::Config, name) else {
            return vec![SettingsEvent::Say("There are no files here".to_string())];
        };
        if parts.is_empty() {
            return edit(path, None);
        }
        let text = host.ensure_config().and_then(|()| world.read(Place::Config, FILE));
        let line = text.ok().flatten().and_then(|text| line_of(&text, parts));
        let mut events = edit(path, line);
        if line.is_none() {
            let name = parts.join(".");
            let text = format!("{name} is not in the config file, so it has its default");
            events.push(SettingsEvent::Say(text));
        }
        events
    }
}
