//! The settings of the real plugins, as the form of the engine shows them.

use navgator_core::{host::Host, memory::Memory, plugin::Info, user};
use navgator_panel::shell::schema_in_words;
use serde_json::Map;
use std::sync::Arc;

/// What each plugin says about itself, with what the host adds to that.
fn infos() -> impl Iterator<Item = Info> {
    let plugins = navgator_plugins::plugins(&Arc::new(navgator_plugins::mac()));
    let host = Host::start(Arc::new(Memory::new(|job| job())), plugins);
    host.plugins().filter(|info| info.id != user::ID)
}

// spec: docs/specs/settings.md#15
#[test]
fn every_built_in_plugin_says_how_it_works() {
    for info in infos() {
        let (plain, how) = info.about.split_once(" (").expect(&info.id);
        assert!(!plain.is_empty() && how.contains(')'), "{}: {}", info.id, info.about);
        let how = how.split(')').next().unwrap_or_default().to_lowercase();
        assert_ne!(how, info.name.to_lowercase(), "it only repeats the name");
        let texts = [info.source, info.settings].into_iter().flatten().map(|all| all.to_string());
        let texts = texts.chain([info.about]).collect::<String>();
        assert_eq!(texts.matches('(').count(), texts.matches(')').count(), "{texts}");
    }
}

// spec: docs/specs/forms.md#6
#[test]
fn every_built_in_schema_has_its_fields() {
    let mut told = Vec::new();
    for info in infos() {
        for (part, schema) in [("source", info.source), ("settings", info.settings)] {
            let schema = schema.unwrap_or_default();
            let fields = schema_in_words(&schema);
            let keys = schema["properties"].as_object().map_or(0, Map::len);
            assert_eq!(fields.len(), keys, "{} {part}: {schema}", info.id);
            told.extend(fields.into_iter().map(|field| format!("{} {field}", info.id)));
        }
    }
    told.sort();
    assert_eq!(
        told,
        [
            "apps first: picked",
            "apps hide: picked",
            "clipboard days: one of 5",
            "clipboard most: number by 10",
            "clipboard pictures: number by 10",
            "clipboard text: one of 2",
            "dock css: text",
            "dock duration: number by 1",
            "dock popup: one of 2",
            "dock theme: one of 4",
            "finder enter: one of 2",
            "folders depth: number by 1",
            "folders hide: list",
            "folders path: text",
            "generator length: number by 1",
            "generator signs: text",
            "generator words: number by 1",
            "git layout: one of 2",
            "git repos: text",
            "git run: words",
            "git worktrees: text",
            "github active: one of 4",
            "github every: one of 4",
            "github owners: list",
            "github program: text",
            "github pulls: one of 2",
            "github show: any of 4",
            "github skip: list",
            "keyboard all: picked",
            "keyboard built_in: picked",
            "keyboard external: picked",
            "keys alone: one of 2",
            "keys always: pressed",
            "keys capitals: one of 2",
            "keys digits: one of 2",
            "keys duration: 50 to 60000 by 250",
            "keys fade: one of 2",
            "keys letters: one of 2",
            "keys media: one of 2",
            "keys modifiers: one of 2",
            "keys most: 1 to 12 by 1",
            "keys mouse: one of 2",
            "keys never: pressed",
            "keys not_in: picked",
            "keys offset: 0 to 2000 by 10",
            "keys on: one of 2",
            "keys place: one of 9",
            "keys repeats: one of 3",
            "keys screen: one of 4",
            "keys shortcuts: one of 2",
            "keys size: 50 to 400 by 25",
            "keys special: one of 2",
            "keys stack: one of 2",
            "keys theme: one of 3",
            "keys unshared: one of 2",
            "notes folder: text",
            "screenshots text: one of 2",
            "snippets folder: text",
            "windows gap: number by 1",
        ]
    );
}
