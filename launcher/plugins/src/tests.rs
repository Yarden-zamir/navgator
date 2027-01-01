//! What every plugin keeps, asked as the host asks. The helpers are for the
//! tests of each one, so that these also stand where the host does.

use super::*;
use navgator_core::{
    item::{Item, ItemId},
    memory::hear,
    plugin::{Batch, Cancel, Outcome, Scan, Step, Values},
    problem::Problem,
};
use serde_json::{json, Map, Value};

/// One case in each line, with a bar before each part but the first.
pub fn table<const N: usize>(text: &str) -> Vec<[&str; N]> {
    let lines = text.lines().map(str::trim_end).filter(|line| !line.is_empty());
    let cases = lines.map(|line| {
        let parts = line.split(" |").map(str::trim).collect::<Vec<_>>();
        parts.try_into().unwrap_or_else(|_| panic!("{N} parts: {line}"))
    });
    cases.collect()
}

/// What it brings, or what it finds for a text.
pub fn brings(plugin: &dyn Plugin, text: Option<&str>) -> Vec<Item> {
    let scan = Scan::default();
    let heard = hear(&Cancel::default(), |sink| match text {
        Some(text) => plugin.search(&scan, text, sink),
        None => plugin.scan(&scan, sink),
    });
    heard.end().clone().expect("it works");
    let puts = heard.items.into_iter().filter_map(|batch| match batch {
        Batch::Put(items) => Some(items),
        _ => None,
    });
    puts.flatten().collect()
}

pub fn runs(plugin: &dyn Plugin, item: Option<&Item>, id: &str) -> Result<Outcome, Problem> {
    let ask = |sink| plugin.run(item, id, &Values::new(), sink);
    match hear(&Cancel::default(), ask).last()? {
        Step::Finished(outcome) => Ok(outcome),
        other => panic!("the end comes last: {other:?}"),
    }
}

/// The ids of what can be done with it, the best first.
pub fn acts(plugin: &dyn Plugin, item: &Item) -> String {
    let mut all = plugin.actions(item);
    all.sort_by_key(|action| -action.rank);
    all.into_iter().map(|action| action.id).collect::<Vec<_>>().join(" ")
}

/// A folder, and a Mac whose home and files are in it.
pub fn desk() -> (tempfile::TempDir, Arc<world::Mac>) {
    let folder = tempfile::tempdir().expect("a folder");
    let [home, config, user, cache] =
        ["home", "config", "user", "cache"].map(|name| folder.path().join(name));
    (folder, Arc::new(world::Mac::at(&PRODUCT, first::text, home, config, user, cache)))
}

// spec: docs/specs/user-data.md#9
// spec: docs/specs/actions.md#3
// spec: docs/specs/keys-on-screen.md#7
// spec: docs/specs/other-apps.md#12
#[test]
fn every_plugin_keeps_the_contract() {
    let (_folder, mac) = desk();
    let mut private = Vec::new();
    for plugin in plugins(&mac) {
        let (plugin, info) = (&*plugin, plugin.info());
        let id = info.id.as_str();
        assert!(!info.name.is_empty() && !info.about.is_empty() && info.icon.is_some(), "{id}");
        private.extend(info.private.then(|| info.id.clone()));

        // The form offers what the plugin reads, and a mistake is said.
        if let Some(schema) = &info.settings {
            let usual = |one: &Value| match &one["default"] {
                Value::Null if one["type"] == "array" => json!([]),
                usual => usual.clone(),
            };
            let all = schema["properties"].as_object().expect("properties").iter();
            let all = all.map(|(key, one)| (key.clone(), usual(one))).collect::<Map<_, _>>();
            assert_eq!(plugin.configure(&all.into()), Ok(()), "{id}");
            let problem = plugin.configure(&json!({ "colour": "red" })).expect_err(id);
            assert!(problem.to_string().contains("colour"), "{problem}");
        }
        assert_eq!(plugin.configure(&Value::Null), Ok(()), "{id}");

        // It leaves alone what it does not know.
        let odd = Item::new(ItemId::new("reef:1"), "reef", "Reef");
        assert!(plugin.actions(&odd).is_empty() && plugin.tabs(&odd).is_empty(), "{id}");
        assert!(runs(plugin, None, "dance").is_err(), "{id}");

        // Each command does one thing, and asks before what cannot be undone.
        if !["system", "pointer", "windows", "menus", "generator", "keys"].contains(&id) {
            continue;
        }
        let items = brings(plugin, None);
        let commands = items.iter().filter(|item| item.kind != "window").collect::<Vec<_>>();
        let ids = commands.iter().map(|item| &item.id).collect::<std::collections::HashSet<_>>();
        assert!(!ids.is_empty() && ids.len() == commands.len(), "{id}");
        for item in commands {
            let action = plugin.actions(item).into_iter().max_by_key(|one| one.rank);
            let action = action.unwrap_or_else(|| panic!("{} does nothing", item.id));
            let hard = ["empty", "restart", "shut", "log-out"];
            let hard = hard.iter().any(|word| item.id.as_str().contains(word));
            assert_eq!((action.rank, action.confirm.is_some()), (1000, hard), "{}", item.id);
        }
    }
    // Copied things, commands and talks with agents, own texts, passwords, and the
    // titles and menus of other apps. All others bring names of files, projects,
    // apps and commands.
    let wanted = ["clipboard", "atuin", "notes", "snippets", "generator", "windows", "menus"];
    assert_eq!(private, wanted);
}
