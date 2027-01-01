//! What navgator is, without the outside world: the launcher for everything on
//! a Mac, built with the engine.

// spec: docs/specs/launcher.md

mod reads;
mod words;

use navgator_core::product::Product;
pub use reads::{reads, takes};
pub use words::{flag, git, kind, kinds};

pub const PRODUCT: Product = Product {
    name: "Navgator",
    id: "navgator",
    bundle: "com.yarden-zamir.navgator",
    version: env!("CARGO_PKG_VERSION"),
    install: "scripts/install-app.sh",
    about: "everything you can open, one key away",
    defaults: include_str!("default.toml"),
    presets: &[
        ("projects", include_str!("presets/projects.toml")),
        ("launcher", include_str!("presets/launcher.toml")),
        ("writing", include_str!("presets/writing.toml")),
        ("everything", include_str!("presets/everything.toml")),
        ("empty", include_str!("presets/empty.toml")),
    ],
    ideas: &[
        ("Hide archived repos", "is:archived"),
        ("Hide forks that nobody touched", "is:remote is:untouched"),
        (
            "Hide repos of others without a push in 90 days",
            "is:remote kind:repo !is:mine !is:starred changed:>90d",
        ),
        ("Hide templates that are not cloned", "is:remote is:template"),
    ],
    takes: "a name, owner/name, URL, #12, or branch",
    pastes: "a repo, URL, #12, branch",
    editors: &[
        ("dev.zed.Zed", "Contents/MacOS/cli", &[]),
        ("com.todesktop.230313mzl4w4u92", "Contents/Resources/app/bin/cursor", &["-g"]),
        ("com.microsoft.VSCode", "Contents/Resources/app/bin/code", &["-g"]),
        ("com.microsoft.VSCodeInsiders", "Contents/Resources/app/bin/code", &["-g"]),
        ("com.vscodium", "Contents/Resources/app/bin/codium", &["-g"]),
        ("com.exafunction.windsurf", "Contents/Resources/app/bin/windsurf", &["-g"]),
        ("dev.zed.Zed-Preview", "Contents/MacOS/cli", &[]),
        ("com.sublimetext.4", "Contents/SharedSupport/bin/subl", &[]),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{
        config::{change, Config, Shortcut, FILE},
        memory::Memory,
        plugin::Info,
        presets,
        query::Query,
        world::{Place, World},
    };
    use serde_json::{json, Value};

    // spec: docs/specs/launcher.md#2
    #[test]
    fn it_has_a_start_without_a_config() {
        let config = Config::parse("", &PRODUCT).expect("valid");
        assert!(!config.sources.is_empty() && !config.rules.is_empty());
        let searches = config.rules.iter().map(|rule| &**rule.when.text());
        for text in searches.chain(PRODUCT.ideas.iter().map(|(_, when)| *when)) {
            assert_eq!(Query::parse(text).to_string(), text, "no lost term");
        }
    }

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
        let presets = presets::all(&Memory::new(|job| job()).of(&PRODUCT)).expect("they are valid");
        let get = |id: &str| presets.iter().find(|preset| preset.id == id).expect(id);
        let own =
            "# mine\n[[sources]]\nplugin = \"folders\"\noff = false # on\npath = \"~/tide\"\n\
                   [plugins.finder]\nenter = \"open\"\n[shortcuts]\n\"ctrl+alt+v\" = \"moon\"\n";
        let world = Memory::new(|job| job()).of(&PRODUCT).with(Place::Config, FILE, own);
        let apply = |id: &str| {
            change::edit(&world, |now| get(id).apply(now, &plugins())).expect("it fits");
            world.read(Place::Config, FILE).expect("it reads").unwrap_or_default()
        };
        let text = apply("launcher");
        assert!(text.contains("off = false # on"), "{text}");
        let config = Config::parse(&text, &PRODUCT).expect("valid");
        assert!(text.starts_with("# mine") || text.contains("# mine"), "{text}");
        assert_eq!(config.off, ["folders", "web"]);
        let sources = config.sources.iter().map(|source| source.plugin.as_str());
        assert_eq!(sources.collect::<Vec<_>>(), ["folders", "finder", "clipboard"]);
        assert_eq!(config.plugins["finder"]["enter"], "open", "a setting of the user stays");
        assert_eq!(config.shortcuts["ctrl+alt+v"], Shortcut::Search("moon".to_string()));
        assert_eq!(config.shortcuts["ctrl+alt+f"], Shortcut::Search("in:finder".to_string()));
        assert!(get("launcher").is_used(&config, &plugins()));

        let back = apply("projects");
        let config = Config::parse(&back, &PRODUCT).expect("valid");
        assert_eq!(config.off, ["clipboard", "finder"]);
        assert_eq!(config.sources[0].options["path"], "~/tide");
        assert_eq!(config.views[0].word(), "needs-me");
        let again = apply("projects");
        assert_eq!(again, back, "the second time changes nothing");
    }
}
