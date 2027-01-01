use super::{data::Made, *};
use crate::id;
use navgator_core::{
    config::Config,
    flow::{Flow, Job},
    host::Preview,
    item::{Icon, ItemId},
    list::{Ask, Row, View},
    plugin::{Effect, Event, Outcome, Step},
    query::Query,
    sync::Held,
};
use navgator_product::flag;
use std::sync::Mutex;

fn start() -> Arc<Host> {
    super::host(Memory::new(|job| job()).of(&navgator_product::PRODUCT), Arc::new(|_, job| job()))
}

fn finds(host: &Arc<Host>, text: &str, name: &str) -> bool {
    let catalog = host.catalog();
    let ask = Ask { text: text.to_string(), now: NOW, ..Ask::default() };
    let is =
        |row: &Row| matches!(row, Row::Item(row) if catalog.entries[row.entry].item.name == name);
    View::of(&catalog, &ask).rows.iter().any(is)
}

/// Run an action with its values, and say what came out.
fn run(
    host: &Arc<Host>,
    on: &ItemId,
    name: &str,
    values: &[(&str, &str)],
) -> Result<Outcome, String> {
    let item = host.catalog().get(on).expect("the item").item.clone();
    let mut all = host.actions(&item).into_iter().chain(host.creators(Some(&item)));
    let action = all.find(|action| action.id == name).expect("the action");
    let values = values.iter().map(|(key, value)| ((*key).to_string(), (*value).to_string()));
    let last = Arc::new(Mutex::new(Err("it said nothing".to_string())));
    let heard = Arc::clone(&last);
    let mut flow = Flow::new(Job::new(action, Some(Arc::new(item))), &host.config());
    flow.fill(values.collect()).expect("it lacks nothing");
    flow.agree();
    flow.run(host, move |event| match event {
        Event::Item(Step::Finished(outcome)) => *heard.held() = Ok(outcome),
        Event::Item(_) | Event::Done(Ok(())) => {}
        Event::Done(Err(problem)) => *heard.held() = Err(problem.to_string()),
    });
    let last = last.held().clone();
    last
}

// spec: docs/specs/plugins.md#1
#[test]
fn both_configs_are_valid_and_every_item_has_previews_that_come() {
    for (text, count) in [(PROJECTS, 25), (SERVERS, 0)] {
        let config = Config::parse(text, &navgator_product::PRODUCT).expect("a valid config");
        config.keymap().expect("valid keys");
        assert!(config.rules.iter().all(|rule| *rule.when.query() != Query::default()));
        let host = start();
        host.write_config(text).expect("a valid config");
        let catalog = host.catalog();
        assert!(catalog.sources.iter().all(|source| source.problem.is_none()));
        let repos = catalog.entries.iter().filter(|entry| entry.item.kind == "repo").count();
        assert!(repos >= count && (repos == 0) == (count == 0), "{repos}");
        for entry in &catalog.entries {
            // The rule of the config hides it.
            assert!(entry.item.name != "old-site" || entry.hidden.is_some());
            let tabs = host.tabs(&entry.item);
            assert!(!tabs.is_empty(), "{}", entry.item.id);
            for tab in tabs {
                let came = Arc::new(Mutex::new((false, None)));
                let (seen, name) = (Arc::clone(&came), format!("{} {}", entry.item.id, tab.tab.id));
                host.preview(&entry.item, &tab, move |answer| match answer {
                    Preview::Doc { doc, .. } => seen.held().0 = !doc.blocks.is_empty(),
                    Preview::Done(result) => seen.held().1 = Some(result.is_ok()),
                });
                assert_eq!(*came.held(), (true, Some(true)), "{name}");
            }
        }
    }
}

#[test]
fn every_website_has_its_logo_and_its_page() {
    let made = Made::load();
    for item in made.code.items().iter().chain(&made.github.items()).chain(&made.far) {
        if let Some(Icon::Url(url)) = &item.icon {
            assert!(logo::at(url).is_some(), "{url}");
        }
        if let Some(site) = &item.site {
            let name = site_name(&site.url).expect("a made-up address");
            let sites = concat!(env!("CARGO_MANIFEST_DIR"), "/../site/demo/sites");
            let page = format!("{sites}/{name}/index.html");
            assert!(std::path::Path::new(&page).exists(), "{page}");
        }
    }
}

#[test]
fn what_the_visitor_makes_and_removes_is_there_and_gone() {
    let host = start();
    let (tidepool, new) = (id("acorn/tidepool"), id("acorn/tidepool/bluetooth"));
    let made = run(&host, &tidepool, "worktree", &[("branch", "#37")]).expect("it works");
    assert_eq!(made.select, Some(new.clone()));
    assert_eq!(host.catalog().get(&new).unwrap().item.facts["branch"], "feat/bluetooth");
    let twice = run(&host, &tidepool, "worktree", &[("branch", "#37")]);
    assert!(twice.unwrap_err().contains("bluetooth is already there"));
    run(&host, &new, "remove", &[]).expect("it is clean");
    assert!(host.catalog().get(&new).is_none());
    let dirty = run(&host, &id("acorn/tidepool/moon-phase"), "remove", &[]);
    assert!(dirty.unwrap_err().contains("changed files"));
    // Beside a plain clone, not in it. It stays when the config goes and comes.
    let made = run(&host, &id("acorn/moss"), "worktree", &[("branch", "feat/fern")]);
    assert_eq!(made.unwrap().select, Some(id("acorn/moss.fern")));
    for config in [SERVERS, PROJECTS] {
        host.write_config(config).expect("a valid config");
    }
    assert!(host.catalog().get(&id("acorn/moss.fern")).is_some());
    // A clone takes the place of its page.
    run(&host, &ItemId::new("github:someone/kelp"), "clone", &[]).expect("it works");
    let catalog = host.catalog();
    let mut kelps = catalog.entries.iter().filter(|entry| entry.item.name == "kelp");
    let kelp = &kelps.next().expect("one").item;
    assert!(kelps.next().is_none() && kelp.is(flag::LOCAL) && kelp.facts["stars"] == "9100");
    assert_eq!(kelp.path.as_deref(), Some("/code/someone/kelp"));
    // A live search finds strangers.
    assert!(!finds(&host, "whale", "whale-song"));
    host.search("whale");
    assert!(finds(&host, "whale", "whale-song"));
}

#[test]
fn a_restart_brings_the_service_back() {
    let host = start();
    host.write_config(SERVERS).expect("a valid config");
    assert!(finds(&host, "is:down", "queue"));
    let queue = ItemId::new("ssh:lantern-3/queue");
    run(&host, &queue, "restart", &[]).expect("it works");
    assert!(!host.catalog().get(&queue).unwrap().item.is("down"));
    let tunnel = run(&host, &queue, "tunnel", &[("local", "1"), ("remote", "2")]);
    assert!(matches!(tunnel.unwrap().then, Some(Effect::Terminal { .. })));
}
