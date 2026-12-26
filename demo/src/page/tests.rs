use super::*;
use crate::id;
use navgator_core::{
    config::Config,
    host::Preview,
    item::{flag, ItemId},
    list::{Ask, Row, View},
    plugin::{Effect, Event, Values},
    query::Query,
};
use std::sync::Mutex;

fn start() -> Arc<Host> {
    super::host(Memory::new(|job| job()), Arc::new(|_, job| job()))
}

fn rows(host: &Arc<Host>, text: &str) -> Vec<String> {
    let catalog = host.catalog();
    let ask = Ask {
        text: text.to_string(),
        now: NOW,
        ..Ask::default()
    };
    View::of(&catalog, &ask)
        .rows
        .into_iter()
        .filter_map(|row| match row {
            Row::Item(row) => Some(catalog.entries[row.entry].item.name.clone()),
            _ => None,
        })
        .collect()
}

/// Run an action with its values, and say what came out.
fn run(
    host: &Arc<Host>,
    on: &ItemId,
    name: &str,
    values: &[(&str, &str)],
) -> Result<Outcome, String> {
    let item = host.catalog().get(on).expect("the item").item.clone();
    let mut all = host
        .actions(&item)
        .into_iter()
        .chain(host.creators(Some(&item)));
    let action = all.find(|action| action.id == name).expect("the action");
    let values = values
        .iter()
        .map(|(key, value)| ((*key).to_string(), (*value).to_string()));
    let came = Arc::new(Mutex::new(Err("nothing came".to_string())));
    let result = Arc::clone(&came);
    host.run(
        Some(&item),
        &action,
        &values.collect::<Values>(),
        move |event| {
            let mut result = result.lock().unwrap();
            match event {
                Event::Item(Step::Finished(outcome)) => *result = Ok(outcome),
                Event::Done(Err(problem)) => *result = Err(problem.to_string()),
                _ => {}
            }
        },
    );
    let result = came.lock().unwrap().clone();
    result
}

#[test]
fn there_is_enough_to_look_at() {
    let host = start();
    let catalog = host.catalog();
    let repos = catalog
        .entries
        .iter()
        .filter(|entry| entry.item.kind == "repo");
    assert!(repos.count() >= 25);
    assert!(catalog
        .sources
        .iter()
        .all(|source| source.problem.is_none()));
    let old = catalog
        .entries
        .iter()
        .find(|entry| entry.item.name == "old-site");
    assert!(
        old.is_some_and(|entry| entry.hidden),
        "the rule of the config hides it"
    );
}

#[test]
fn every_item_has_previews_that_come() {
    for config in [PROJECTS, SERVERS] {
        let host = start();
        host.write_config(config).expect("a valid config");
        for entry in &host.catalog().entries {
            let tabs = host.tabs(&entry.item);
            assert!(!tabs.is_empty(), "{}", entry.item.id);
            for tab in tabs {
                let came = Arc::new(Mutex::new((false, None)));
                let (seen, name) = (
                    Arc::clone(&came),
                    format!("{} {}", entry.item.id, tab.tab.id),
                );
                host.preview(&entry.item, &tab, move |answer| match answer {
                    Preview::Doc { doc, .. } => seen.lock().unwrap().0 = !doc.blocks.is_empty(),
                    Preview::Done(result) => seen.lock().unwrap().1 = Some(result.is_ok()),
                });
                assert_eq!(*came.lock().unwrap(), (true, Some(true)), "{name}");
            }
        }
    }
}

#[test]
fn every_website_has_its_logo_and_its_page() {
    let data = Data::load();
    for item in data.here.iter().chain(&data.away).chain(&data.far) {
        if let Some(Icon::Url(url)) = &item.icon {
            assert!(logo::at(url).is_some(), "{url}");
        }
        if let Some(site) = &item.site {
            let name = site_name(&site.url).expect("a made-up address");
            let page = format!(
                "{}/../site/demo/sites/{name}/index.html",
                env!("CARGO_MANIFEST_DIR")
            );
            assert!(std::path::Path::new(&page).exists(), "{page}");
        }
    }
}

#[test]
fn a_new_worktree_is_there_and_can_go() {
    let host = start();
    let made = run(
        &host,
        &id("acorn/tidepool"),
        "worktree",
        &[("branch", "#37")],
    )
    .expect("it works");
    let new = id("acorn/tidepool/bluetooth");
    assert_eq!(made.select, Some(new.clone()));
    assert_eq!(
        host.catalog().get(&new).unwrap().item.facts["branch"],
        "feat/bluetooth"
    );
    run(&host, &new, "remove", &[]).expect("it is clean");
    assert!(host.catalog().get(&new).is_none());
    let dirty = run(&host, &id("acorn/tidepool/moon-phase"), "remove", &[]);
    assert!(dirty.unwrap_err().contains("changed files"));
    // Beside a plain clone, not in it.
    let made = run(
        &host,
        &id("acorn/moss"),
        "worktree",
        &[("branch", "feat/fern")],
    );
    assert_eq!(made.unwrap().select, Some(id("acorn/moss.fern")));
}

#[test]
fn a_clone_takes_the_place_of_the_page() {
    let host = start();
    run(&host, &ItemId::new("github:someone/kelp"), "clone", &[]).expect("it works");
    let catalog = host.catalog();
    let kelps = catalog
        .entries
        .iter()
        .filter(|entry| entry.item.name == "kelp");
    let kelps = kelps.map(|entry| &entry.item).collect::<Vec<_>>();
    let [kelp] = kelps.as_slice() else {
        panic!("one item: {kelps:?}");
    };
    assert!(kelp.is(flag::LOCAL) && kelp.path.as_deref() == Some("/code/someone/kelp"));
    assert_eq!(kelp.facts["stars"], "9100");
}

#[test]
fn a_live_search_finds_strangers() {
    let host = start();
    assert!(!rows(&host, "whale").contains(&"whale-song".to_string()));
    host.search("whale");
    assert!(rows(&host, "whale").contains(&"whale-song".to_string()));
}

#[test]
fn a_restart_brings_the_service_back() {
    let host = start();
    host.write_config(SERVERS).expect("a valid config");
    assert!(host
        .catalog()
        .entries
        .iter()
        .all(|entry| entry.item.kind != "repo"));
    assert!(rows(&host, "is:down").contains(&"queue".to_string()));
    let queue = ItemId::new("ssh:lantern-3/queue");
    run(&host, &queue, "restart", &[]).expect("it works");
    assert!(!host.catalog().get(&queue).unwrap().item.is("down"));
    let tunnel = run(&host, &queue, "tunnel", &[("local", "1"), ("remote", "2")]);
    assert!(matches!(
        tunnel.unwrap().then,
        Some(Effect::Terminal { .. })
    ));
}

#[test]
fn changes_stay_when_the_config_goes_and_comes() {
    let host = start();
    run(&host, &id("acorn/moss"), "worktree", &[("branch", "fern")]).expect("it works");
    host.write_config(SERVERS).expect("a valid config");
    host.write_config(PROJECTS).expect("a valid config");
    assert!(host.catalog().get(&id("acorn/moss.fern")).is_some());
}

#[test]
fn the_configs_say_what_they_mean() {
    for text in [PROJECTS, SERVERS] {
        let config = Config::parse(text).expect("a valid config");
        config.keymap().expect("valid keys");
        for rule in &config.rules {
            assert_ne!(Query::parse(&rule.when), Query::default(), "{}", rule.when);
        }
    }
}
