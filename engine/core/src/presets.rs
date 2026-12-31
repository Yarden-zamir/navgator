//! Sets of plugins to start with. A preset turns plugins on and off and gives
//! them a start. It never takes a source, a setting or a key of the user away,
//! so going from one to another loses nothing.

// spec: docs/specs/settings.md

use crate::{
    config::{change::Now, Config, Shortcut, View},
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

/// Those of the product, then those of the user. One of theirs with the name of a
/// built-in one takes its place.
pub fn all(world: &dyn World) -> Result<Vec<Preset>, Problem> {
    let read = |id: &str, text: &str| {
        let preset = toml::from_str::<Preset>(text).map_err(|error| {
            Problem::new(format!("The preset {id:?} has a mistake")).because(error)
        })?;
        Ok::<_, Problem>(Preset { id: id.to_string(), ..preset })
    };
    let mut all = Vec::new();
    for (id, text) in world.product().presets {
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
    /// Put this preset into the config. `plugins` are all that there are.
    pub fn apply(&self, now: &mut Now, plugins: &[Info]) -> Result<(), Problem> {
        let config = now.config.clone();
        let is_on = |info: &&Info| self.plugins.contains(&info.id);
        let off = plugins.iter().filter(|info| info.id != user::ID && !is_on(info));
        // One from a folder is the user's own choice.
        let off = off.filter(|info| info.folder.is_none()).map(|info| &info.id);
        let off = off.collect::<Vec<_>>();
        if !off.iter().copied().eq(&config.off) {
            now.put("off", json!(off));
        }

        let mut on = plugins.iter().filter(is_on).collect::<Vec<_>>();
        on.sort_by_key(|info| self.plugins.iter().position(|id| *id == info.id));
        for info in on {
            // One that needs to know more, such as a path, waits for the user.
            let needs = info.source.as_ref().map(|schema| &schema["required"]);
            let ready = needs.is_some_and(|needs| needs.as_array().is_none_or(Vec::is_empty));
            if ready && !config.sources.iter().any(|source| source.plugin == info.id) {
                now.list("sources")?.push(json!({ "plugin": info.id }));
            }
        }
        for (key, shortcut) in &self.shortcuts {
            let has = config.shortcuts.values().any(|have| have == shortcut);
            if !has && !config.shortcuts.contains_key(key) {
                now.part("shortcuts")?.insert(key.clone(), json!(shortcut));
            }
        }
        for view in &self.views {
            if !config.views.iter().any(|have| have.name == view.name) {
                now.list("views")?.push(json!(view));
            }
        }
        for (id, settings) in &self.settings {
            if !config.plugins.contains_key(id) {
                now.part("plugins")?.insert(id.clone(), settings.clone());
            }
        }
        Ok(())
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
    use crate::product::Product;

    // spec: docs/specs/settings.md#11
    #[test]
    fn a_preset_of_the_user_joins_the_others() {
        let product: &'static Product = &Product {
            presets: &[("empty", "name = \"Start empty\""), ("reef", "name = \"Reef\"")],
            ..Product::BARE
        };
        let world = Memory::new(|job| job())
            .of(product)
            .with(Place::Config, "presets/mine.toml", "name = \"Mine\"\nplugins = [\"web\"]\n")
            .with(Place::Config, "presets/empty.toml", "name = \"Bare\"\n");
        let names = all(&world).expect("valid").into_iter().map(|preset| preset.name);
        let names = names.collect::<Vec<_>>();
        assert!(
            names.contains(&"Mine".to_string())
                && names.contains(&"Reef".to_string())
                && names.contains(&"Bare".to_string())
        );
        assert!(!names.contains(&"Start empty".to_string()));
        let bad = Memory::new(|job| job()).with(Place::Config, "presets/bad.toml", "nmae = 1\n");
        assert!(all(&bad).is_err());
    }
}
