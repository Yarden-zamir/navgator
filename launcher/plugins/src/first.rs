//! The first start: a config with the folders of this Mac that hold repos.

use crate::{folders, world::Mac};
use navgator_core::{
    config::{Config, Source},
    plugin::Cancel,
    problem::Problem,
};
use navgator_product::PRODUCT;
use serde::Serialize;
use serde_json::Map;

const HEAD: &str = "# The config of navgator. It started with the folders of this Mac that hold
# repos. A part that is not here has its default.

";

#[derive(Serialize)]
struct Sources {
    sources: Vec<Source>,
}

pub fn text(mac: &Mac) -> Result<String, Problem> {
    let found = folders::with_repos(mac.home(), &Cancel::default());
    let mut sources = found
        .into_iter()
        .map(|found| Source {
            plugin: folders::ID.to_string(),
            name: None,
            off: false,
            options: Map::from_iter([("path".to_string(), found.value.into())]),
        })
        .collect::<Vec<_>>();
    let usual = Config::parse("", &PRODUCT)?.sources.into_iter();
    sources.extend(usual.filter(|source| source.plugin != folders::ID));
    let text = toml::to_string(&Sources { sources })
        .map_err(|error| Problem::new("Cannot write the first config").because(error))?;
    Ok(format!("{HEAD}{text}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{git::fixture::Desk, tests::desk};
    use navgator_core::{
        config::FILE,
        world::{Place, World},
    };
    use navgator_mac::first_config;

    // spec: docs/specs/settings.md#1
    #[test]
    fn the_first_config_has_the_folders_with_repos() {
        let repos = Desk::new();
        repos.clone_of("acorn/tidepool");
        for (with_repos, plugins) in [(true, "folders github"), (false, "github")] {
            let (_folder, mac) = desk();
            std::fs::create_dir_all(mac.home()).expect("a folder");
            if with_repos {
                std::fs::rename(repos.path("code"), mac.home().join("code")).expect("moved");
            }
            first_config(&mac).expect("written");
            let read = || {
                let text = mac.read(Place::Config, FILE).expect("readable").expect("it is there");
                Config::parse(&text, &PRODUCT).expect("valid")
            };
            let config = read();
            let all = config.sources.iter().map(|one| one.plugin.as_str()).collect::<Vec<_>>();
            assert_eq!(all.join(" "), plugins);
            let path = config.sources[0].options.get("path").and_then(|path| path.as_str());
            assert_eq!(path.is_some_and(|path| path.ends_with("home/code")), with_repos);
            assert!(!config.rules.is_empty(), "the rest has its default");
            // What the user wrote stays.
            mac.write(Place::Config, FILE, "sources = []\n").expect("written");
            first_config(&mac).expect("fine");
            assert!(read().sources.is_empty());
        }
    }
}
