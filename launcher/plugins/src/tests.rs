//! What every plugin keeps, asked as the host asks. The helpers are for the
//! tests of each one, so that these also stand where the host does.

use super::*;
use navgator_core::{
    config::FILE,
    item::{Item, ItemId},
    memory::{hear, Memory},
    plugin::{Batch, Cancel, Outcome, Scan, Step, Values},
    problem::Problem,
};
use serde_json::{json, Map, Value};
use std::{
    fs,
    sync::atomic::{AtomicI64, Ordering},
};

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

/// A form writes each value that the user passes. All of them pass here, for every
/// plugin whose things are only in its own store, and nothing of the user goes.
// spec: docs/specs/settings.md#25
// spec: docs/specs/user-data.md#10
// spec: docs/specs/clipboard.md#5
#[test]
fn a_value_that_passes_by_takes_nothing() {
    const DAY: i64 = 86_400;
    let (folder, mac) = desk();
    let today = navgator_core::world::World::now(&*mac);
    let write = |name: &str, text: &str| {
        let path = folder.path().join(name);
        fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        fs::write(path, text).expect("written");
    };
    for name in ["config/notes/tide.md", "config/snippets/tide.md", "other/reef.md"] {
        write(name, "moon");
    }
    let clip = |at: i64| {
        let (id, at) = (format!("c{at}"), today - at * 20 * DAY);
        json!({ "id": id, "at": at, "body": { "text": format!("kelp {at}") } })
    };
    let asked = json!({ "most": 500, "pictures": 100, "days": 90 });
    let clips = (0..4).map(clip).collect::<Vec<_>>();
    let clips = json!({ "clips": clips, "seen": today, "rule": { "asked": asked } });
    write("user/clipboard/clips.json", &clips.to_string());

    let all = plugins(&mac).into_iter().filter(|plugin| plugin.info().private);
    let all = all.collect::<Vec<_>>();
    let config = all.iter().map(|one| format!("[[sources]]\nplugin = {:?}\n", one.info().id));
    let clock = Arc::new(AtomicI64::new(today));
    let now = Arc::clone(&clock);
    let world = Memory::new(|job| job()).with(Place::Config, FILE, &config.collect::<String>());
    let world = world.clock(move || now.load(Ordering::SeqCst));
    let world = Arc::new(world);
    let host = Host::start(Arc::clone(&world) as _, all.clone());
    for entry in &host.catalog().entries {
        if ["clip", "note", "snippet"].contains(&entry.item.kind.as_str()) {
            host.opened(&entry.item.id).expect("it saves");
        }
    }
    // The notes, the snippets and the clips that navgator knows a use of, and all
    // clips that are there.
    let has = || {
        let uses = host.world().read(Place::User, "marks.json").expect("it reads");
        let uses = uses.unwrap_or_default();
        let uses = ["\"note:", "\"snippet:", "\"clip:"].map(|id| uses.matches(id).count());
        let clips = fs::read_to_string(folder.path().join("user/clipboard/clips.json"));
        (uses, clips.expect("the store").matches("kelp").count())
    };
    assert_eq!(has(), ([1, 1, 4], 4));
    let mut passed = 0;
    for info in all.iter().map(|one| one.info()) {
        let schema = info.settings.unwrap_or_default();
        for (key, field) in schema["properties"].as_object().into_iter().flatten() {
            let name = format!("plugins.{}.{key}", info.id);
            let values = match (&field["enum"], field["type"].to_string()) {
                (Value::Array(all), _) => all.clone(),
                (_, kind) if kind.contains("boolean") => vec![json!(true), json!(false)],
                (_, kind) if kind.contains("integer") => vec![json!(1), json!(2)],
                (_, kind) if kind.contains("string") => vec![json!(folder.path().join("other"))],
                (_, kind) => panic!("{name}: what can pass by of {kind}?"),
            };
            for value in values.iter().chain([&Value::Null]) {
                host.set(&name, &name, value).expect(&name);
                host.refresh(&[]);
                assert_eq!(has(), ([1, 1, 4], 4), "{name} = {value}");
                passed += 1;
            }
        }
    }
    assert!(passed > 20, "{passed}");

    // What is really gone is forgotten at once, and the old folder a day later.
    fs::remove_file(folder.path().join("config/snippets/tide.md")).expect("gone");
    host.refresh(&[]);
    assert_eq!(has().0, [1, 0, 4]);
    let other = json!(folder.path().join("other"));
    host.set("notes", "plugins.notes.folder", &other).expect("valid");
    // A start in between knows nothing of the old folder, and begins the day again.
    drop(Host::start(world, all));
    assert_eq!(has().0, [1, 0, 4]);
    for (wait, uses) in [(DAY - 1, [1, 0, 4]), (1, [0, 0, 4])] {
        clock.fetch_add(wait, Ordering::SeqCst);
        host.refresh(&[]);
        assert_eq!(has().0, uses);
    }
}
