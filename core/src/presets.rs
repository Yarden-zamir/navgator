//! Sets of plugins to start with. A preset turns plugins on and off and gives
//! them a start. It never takes a source, a setting or a key of the user away,
//! so going from one to another loses nothing.

// spec: docs/specs/settings.md

use crate::{
    config::{Config, Shortcut, View},
    edit::set_path,
    plugin::Info,
    problem::Problem,
    user,
    world::{Place, World},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The folder of the user's own presets inside that of the config.
pub const FOLDER: &str = "presets";

const BUILT_IN: &[(&str, &str)] = &[
    ("projects", include_str!("presets/projects.toml")),
    ("launcher", include_str!("presets/launcher.toml")),
    ("writing", include_str!("presets/writing.toml")),
    ("everything", include_str!("presets/everything.toml")),
    ("empty", include_str!("presets/empty.toml")),
];

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Preset {
    #[serde(skip)]
    pub id: String,
    pub name: String,
    pub about: String,
    pub sign: String,
    /// What macOS will ask the user to allow, and when.
    pub asks: String,
    /// The plugins that are on. All others are off.
    pub plugins: Vec<String>,
    pub shortcuts: BTreeMap<String, Shortcut>,
    pub views: Vec<View>,
    /// First settings of plugins, by their id.
    pub settings: BTreeMap<String, Value>,
}

/// The built-in ones, then those of the user. One of theirs with the name of a
/// built-in one takes its place.
pub fn all(world: &dyn World) -> Result<Vec<Preset>, Problem> {
    let read = |id: &str, text: &str| {
        let preset = toml::from_str::<Preset>(text).map_err(|error| {
            Problem::new(format!("The preset {id:?} has a mistake")).because(error)
        })?;
        Ok::<_, Problem>(Preset { id: id.to_string(), ..preset })
    };
    let mut all = Vec::new();
    for (id, text) in BUILT_IN {
        all.push(read(id, text)?);
    }
    for file in world.list(Place::Config, FOLDER)? {
        let Some(id) = file.strip_suffix(".toml") else { continue };
        let text = world.read(Place::Config, &format!("{FOLDER}/{file}"))?;
        let own = read(id, &text.unwrap_or_default())?;
        match all.iter_mut().find(|preset| preset.id == own.id) {
            Some(built_in) => *built_in = own,
            None => all.push(own),
        }
    }
    Ok(all)
}

impl Preset {
    /// The text of the config with this preset. `plugins` are all that there
    /// are.
    pub fn apply(&self, text: &str, plugins: &[Info]) -> Result<String, Problem> {
        let config = Config::parse(text)?;
        let is_on = |info: &&Info| self.plugins.contains(&info.id);
        let off = plugins.iter().filter(|info| info.id != user::ID && !is_on(info));
        // One from a folder is the user's own choice.
        let off = off.filter(|info| info.folder.is_none()).map(|info| &info.id);
        let mut text = set_path(text, "off", &json!(off.collect::<Vec<_>>()))?;

        let mut sources = config.sources.clone();
        let mut on = plugins.iter().filter(is_on).collect::<Vec<_>>();
        on.sort_by_key(|info| self.plugins.iter().position(|id| *id == info.id));
        for info in on {
            // One that needs to know more, such as a path, waits for the user.
            let needs = info.source.as_ref().map(|schema| &schema["required"]);
            let ready = needs.is_some_and(|needs| needs.as_array().is_none_or(Vec::is_empty));
            if ready && !sources.iter().any(|source| source.plugin == info.id) {
                let source = json!({ "plugin": info.id });
                sources.push(serde_json::from_value(source).expect("a plugin is enough"));
            }
        }
        if sources != config.sources {
            text = set_path(&text, "sources", &json!(sources))?;
        }
        let mut shortcuts = config.shortcuts.clone();
        for (key, shortcut) in &self.shortcuts {
            if !shortcuts.values().any(|have| have == shortcut) {
                shortcuts.entry(key.clone()).or_insert_with(|| shortcut.clone());
            }
        }
        if shortcuts != config.shortcuts {
            text = set_path(&text, "shortcuts", &json!(shortcuts))?;
        }
        let new =
            self.views.iter().filter(|view| !config.views.iter().any(|v| v.name == view.name));
        let views = config.views.iter().chain(new).collect::<Vec<_>>();
        if views.len() != config.views.len() {
            text = set_path(&text, "views", &json!(views))?;
        }
        for (id, settings) in &self.settings {
            if !config.plugins.contains_key(id) {
                text = set_path(&text, &format!("plugins.{id}"), settings)?;
            }
        }
        Config::parse(&text)?;
        Ok(text)
    }

    /// The preset that the config has now, whatever else is in it.
    pub fn is_used(&self, config: &Config, plugins: &[Info]) -> bool {
        let known = plugins.iter().filter(|info| info.id != user::ID && info.folder.is_none());
        known
            .into_iter()
            .all(|info| self.plugins.contains(&info.id) != config.off.contains(&info.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::Memory;

    fn info(id: &str, source: Option<Value>) -> Info {
        Info { id: id.to_string(), source, ..Info::default() }
    }

    fn plugins() -> Vec<Info> {
        let plain = || Some(json!({ "type": "object", "properties": {} }));
        let folders = json!({ "type": "object", "required": ["path"] });
        vec![
            info("folders", Some(folders)),
            info("clipboard", plain()),
            info("finder", plain()),
            info("web", None),
        ]
    }

    // spec: docs/specs/settings.md#10
    #[test]
    fn going_from_one_to_another_loses_nothing() {
        let presets = all(&Memory::new(|job| job())).expect("they are valid");
        let get = |id: &str| presets.iter().find(|preset| preset.id == id).expect(id);
        let own = "# mine\n[[sources]]\nplugin = \"folders\"\npath = \"~/tide\"\n\
                   [plugins.finder]\nenter = \"open\"\n[shortcuts]\n\"ctrl+alt+v\" = \"moon\"\n";
        let text = get("launcher").apply(own, &plugins()).expect("it fits");
        let config = Config::parse(&text).expect("valid");
        assert!(text.starts_with("# mine") || text.contains("# mine"), "{text}");
        assert_eq!(config.off, ["folders", "web"]);
        let sources = config.sources.iter().map(|source| source.plugin.as_str());
        assert_eq!(sources.collect::<Vec<_>>(), ["folders", "finder", "clipboard"]);
        assert_eq!(config.plugins["finder"]["enter"], "open", "a setting of the user stays");
        assert_eq!(config.shortcuts["ctrl+alt+v"], Shortcut::Search("moon".to_string()));
        assert_eq!(config.shortcuts["ctrl+alt+f"], Shortcut::Search("in:finder".to_string()));
        assert!(get("launcher").is_used(&config, &plugins()));

        let back = get("projects").apply(&text, &plugins()).expect("it fits");
        let config = Config::parse(&back).expect("valid");
        assert_eq!(config.off, ["clipboard", "finder"]);
        assert_eq!(config.sources[0].options["path"], "~/tide");
        assert_eq!(config.views[0].word(), "needs-me");
        let again = get("projects").apply(&back, &plugins()).expect("it fits");
        assert_eq!(again, back, "the second time changes nothing");
    }

    // spec: docs/specs/settings.md#11
    #[test]
    fn a_preset_of_the_user_joins_the_others() {
        let world = Memory::new(|job| job())
            .with(Place::Config, "presets/mine.toml", "name = \"Mine\"\nplugins = [\"web\"]\n")
            .with(Place::Config, "presets/empty.toml", "name = \"Bare\"\n");
        let names = all(&world).expect("valid").into_iter().map(|preset| preset.name);
        let names = names.collect::<Vec<_>>();
        assert!(names.contains(&"Mine".to_string()) && names.contains(&"Bare".to_string()));
        assert!(!names.contains(&"Start empty".to_string()));
        let bad = Memory::new(|job| job()).with(Place::Config, "presets/bad.toml", "nmae = 1\n");
        assert!(all(&bad).is_err());
    }
}
