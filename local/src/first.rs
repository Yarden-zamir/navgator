//! The first start: a config with the folders of this Mac that hold repos.

use crate::{folders, world::Mac};
use navgator_core::{
    config::{Config, Source, FILE},
    plugin::Cancel,
    problem::Problem,
    world::{Place, World},
};
use serde::Serialize;
use serde_json::{Map, Value};

const HEAD: &str = "# The config of navgator. It started with the folders of this Mac that hold
# repos. A part that is not here has its default.

";

#[derive(Serialize)]
struct Sources {
    sources: Vec<Source>,
}

/// Write a config when there is none. Later starts change nothing.
pub fn config(mac: &Mac) -> Result<(), Problem> {
    if mac.read(Place::Config, FILE)?.is_some() {
        return Ok(());
    }
    let text = text(mac)?;
    mac.change(Place::Config, FILE, &mut |have| {
        // Another program can have been faster.
        Ok(have.unwrap_or_else(|| text.clone()))
    })
}

pub fn text(mac: &Mac) -> Result<String, Problem> {
    let found = folders::with_repos(mac.home(), &Cancel::default());
    let mut sources = found
        .into_iter()
        .map(|found| Source {
            plugin: folders::ID.to_string(),
            name: None,
            off: false,
            options: Map::from_iter([("path".to_string(), Value::String(found.value))]),
        })
        .collect::<Vec<_>>();
    let usual = Config::default().sources.into_iter();
    sources.extend(usual.filter(|source| source.plugin != folders::ID));
    let text = toml::to_string(&Sources { sources })
        .map_err(|error| Problem::new("Cannot write the first config").because(error))?;
    Ok(format!("{HEAD}{text}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::fixture::Desk;

    #[test]
    fn the_first_config_has_the_folders_with_repos() {
        let desk = Desk::new();
        desk.clone_of("acorn/tidepool");
        let mac = |home: &str| {
            let place = |name: &str| desk.path("files").join(home).join(name);
            Mac::at(
                desk.path(home),
                place("config"),
                place("user"),
                place("cache"),
            )
        };
        let read = |mac: &Mac| {
            let text = mac.read(Place::Config, FILE).expect("readable");
            Config::parse(&text.expect("it is there")).expect("valid")
        };
        std::fs::create_dir_all(desk.path("home")).expect("a folder");
        std::fs::rename(desk.path("code"), desk.path("home/code")).expect("moved");
        let first = mac("home");
        config(&first).expect("written");
        let sources = read(&first).sources;
        let plugins = sources.iter().map(|one| one.plugin.as_str());
        assert_eq!(plugins.collect::<Vec<_>>(), ["folders", "github"]);
        let path = sources[0].options["path"].as_str().expect("text");
        assert!(path.ends_with("home/code"), "{path}");
        assert!(!read(&first).rules.is_empty(), "the rest has its default");

        // What the user wrote stays.
        first
            .write(Place::Config, FILE, "sources = []\n")
            .expect("written");
        config(&first).expect("fine");
        assert!(read(&first).sources.is_empty());

        // Without a repo there is no folder that is not there.
        std::fs::create_dir_all(desk.path("bare")).expect("a folder");
        let none = mac("bare");
        config(&none).expect("written");
        let sources = read(&none).sources;
        assert!(sources.iter().all(|one| one.plugin != "folders"));
    }
}
