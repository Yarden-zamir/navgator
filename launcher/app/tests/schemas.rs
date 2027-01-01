//! The settings of the real plugins, as the form of the engine shows them.

use navgator_core::{host::Host, memory::Memory, plugin::Info, user};
use navgator_panel::shell::schema_in_words;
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
fn no_built_in_schema_ends_as_a_field_without_a_form() {
    for info in infos() {
        for schema in [info.source, info.settings].into_iter().flatten() {
            let fields = schema_in_words(&schema);
            let keys = schema["properties"].as_object().cloned().unwrap_or_default();
            assert_eq!(fields.len(), keys.len(), "{}: {schema}", info.id);
            for field in fields {
                let (key, takes) = field.split_once(": ").expect("a key and what it takes");
                let word = keys[key]["type"].to_string();
                // Text is only for what is text, and for nothing that has a choice.
                let text = word.contains("string") && keys[key]["enum"].is_null();
                assert_eq!(takes == "text", text, "{} {field}: {}", info.id, keys[key]);
                assert_eq!(
                    matches!(takes, "list" | "words" | "picked" | "pressed"),
                    takes != "text" && word.contains("array") && !takes.starts_with("any of"),
                    "{field}"
                );
            }
        }
    }
}
