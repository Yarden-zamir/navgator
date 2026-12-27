use super::*;
use crate::{git::fixture::Desk, world::Mac};
use navgator_core::{
    catalog::{self, Marks},
    item::Item,
    world::{Place, World},
};
use std::fs;

#[test]
fn only_what_changes_an_item_counts() {
    let item = |path: &str, word: &str| Item::new(ItemId::path(path), word, path);
    let items = [
        item("/code/acorn", kind::GROUP),
        item("/code/acorn/tide", kind::REPO),
        item("/code/acorn/lantern", kind::REPO),
        item("/code/acorn/lantern/main", kind::WORKTREE),
        item("/code/naked.git", kind::REPO),
        item("/code/notes", kind::FOLDER),
    ];
    let catalog = catalog::build(items.iter().map(|one| ("code", one)), &Marks::new(), &[], 0);
    for (path, to) in [
        // git
        ("/code/acorn/tide/.git", Some("/code/acorn/tide/.git")),
        ("/code/acorn/tide/.git/logs", Some("/code/acorn/tide/.git")),
        ("/code/acorn/tide/.git/logs/refs/heads", None),
        ("/code/acorn/tide/.git/objects/1f", None),
        ("/code/acorn/tide/.git/refs/remotes/origin", None),
        (
            "/code/acorn/lantern/.bare/worktrees/x",
            Some("/code/acorn/lantern/.bare"),
        ),
        (
            "/code/naked.git/worktrees/x",
            Some("/code/naked.git/worktrees/x"),
        ),
        // files
        ("/code/acorn/tide/src", None),
        ("/code/acorn/tide", Some("/code/acorn/tide")),
        ("/code/acorn/lantern/main/target/debug", None),
        ("/code/acorn/tide/target/test/.git", None),
        ("/code/notes/deep", None),
        // new things
        ("/code/acorn", Some("/code/acorn")),
        ("/code/acorn/new/.git", Some("/code/acorn/new/.git")),
        ("/code/notes/new/.git", Some("/code/notes/new/.git")),
        ("/code/ferry", Some("/code/ferry")),
    ] {
        let found = relevant(Path::new(path), &catalog);
        assert_eq!(found, to.map(PathBuf::from), "{path}");
    }
}

#[test]
fn an_edit_is_what_a_person_or_an_agent_writes() {
    let item = |path: &str, word: &str| Item::new(ItemId::path(path), word, path);
    let items = [
        item("/code/tide", kind::REPO),
        item("/code/tide/fix", kind::WORKTREE),
    ];
    let found = items.iter().map(|one| ("code", one));
    let catalog = catalog::build(found, &Marks::new(), &[], 0);
    for (path, to) in [
        ("/code/tide", Some("/code/tide")),
        ("/code/tide/src/deep", Some("/code/tide")),
        ("/code/tide/fix/.github", Some("/code/tide/fix")),
        ("/code/tide/fix/target/debug", None),
        ("/code/tide/.git", None),
        ("/code/other", None),
    ] {
        let found = edited(Path::new(path), &catalog);
        assert_eq!(found.as_deref(), to, "{path}");
    }
}

#[test]
fn a_burst_inside_a_checkout_is_no_reason_to_look_at_everything() {
    let items = [
        Item::new(ItemId::path("/code"), kind::GROUP, "code"),
        Item::new(ItemId::path("/code/tide"), kind::REPO, "tide"),
    ];
    let found = items.iter().map(|one| ("code", one));
    let catalog = catalog::build(found, &Marks::new(), &[], 0);
    for (path, inside) in [
        ("/code/tide/node_modules", true),
        ("/code/tide/src/deep", true),
        ("/code/tide", false),
        ("/code/tide/.git", false),
        ("/code/new", false),
        ("/code", false),
    ] {
        assert_eq!(is_inside(Path::new(path), &catalog), inside, "{path}");
    }
}

fn wait(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// The whole way: a real disk, the real plugins and the host.
#[test]
fn the_host_follows_the_disk() {
    let desk = Desk::new();
    let bare = desk.container_of("acorn/lantern");
    let place = |name: &str| desk.path("home").join(name);
    let world = Arc::new(Mac::at(
        desk.path("."),
        place("config"),
        place("user"),
        place("cache"),
    ));
    let config = |folder: &str| {
        let path = desk.path(folder);
        format!("[[sources]]\nplugin = \"folders\"\npath = {path:?}\n")
    };
    world
        .write(Place::Config, "config.toml", &config("code"))
        .expect("written");
    let plugins = crate::plugins(&world);
    let host = Host::start(world, plugins);
    follow(&host);
    let has = |path: &Path| {
        let id = ItemId::path(&path.to_string_lossy());
        host.catalog().get(&id).is_some()
    };
    let ready = || host.catalog().sources.iter().all(|source| !source.loading);
    wait("the first look", || ready() && has(&bare));

    let tree = bare.join("reef");
    let path = tree.to_str().expect("text");
    desk.git_in(&bare, &["worktree", "add", "-q", "-b", "reef", path]);
    wait("a new worktree", || has(&tree));
    desk.git_in(&tree, &["checkout", "-q", "-b", "tide"]);
    wait("another branch", || {
        let catalog = host.catalog();
        let entry = catalog.get(&ItemId::path(path));
        entry.is_some_and(|entry| entry.item.facts["branch"] == "tide")
    });
    let dirty = |path: &Path| {
        let id = ItemId::path(&path.to_string_lossy());
        let catalog = host.catalog();
        catalog.get(&id).is_some_and(|entry| entry.item.is("dirty"))
    };
    let main = bare.join("main");
    fs::create_dir_all(main.join("deep/er")).expect("a folder");
    fs::write(main.join("deep/er/new.txt"), "").expect("written");
    wait("an edit deep inside", || dirty(&main));
    assert!(!dirty(&tree), "only that one");
    let clone = desk.clone_of("ferry/kettle");
    wait("a new owner with a new repo", || has(&clone));
    fs::remove_dir_all(&tree).expect("removed");
    wait("a worktree that went", || !has(&tree));

    // Another config watches another folder.
    fs::create_dir_all(desk.path("other")).expect("a folder");
    host.write_config(&config("other")).expect("valid");
    wait("the old source went", || !has(&clone));
    let new = desk.path("other/islands");
    desk.git(".", &["init", "-q", new.to_str().expect("text")]);
    wait("a repo in the new source", || has(&new));

    // A disk goes and comes back, with something new on it.
    let problem = || host.catalog().sources[0].problem.is_some();
    fs::rename(desk.path("other"), desk.path("away")).expect("moved");
    wait("the problem", problem);
    assert!(has(&new), "the list stays");
    desk.git(
        ".",
        &["init", "-q", desk.path("away/tide").to_str().expect("text")],
    );
    fs::rename(desk.path("away"), desk.path("other")).expect("moved");
    wait("the new one", || {
        has(&desk.path("other/tide")) && !problem()
    });
    let later = desk.path("other/later");
    desk.git(".", &["init", "-q", later.to_str().expect("text")]);
    wait("it is watched again", || has(&later));
}

/// `worktrees = "~/trees/{name}/{branch}"` puts them outside of every source.
#[test]
fn a_worktree_outside_of_the_source_is_followed_too() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let place = |name: &str| desk.path("home").join(name);
    let (config, user, cache) = (place("config"), place("user"), place("cache"));
    let world = Arc::new(Mac::at(desk.path("."), config, user, cache));
    let path = desk.path("code");
    let config = format!("[[sources]]\nplugin = \"folders\"\npath = {path:?}\n");
    world
        .write(Place::Config, "config.toml", &config)
        .expect("written");
    let plugins = crate::plugins(&world);
    let host = Host::start(world, plugins);
    follow(&host);
    let is = |path: &Path, flag: Option<&str>| {
        let id = ItemId::path(&path.to_string_lossy());
        let catalog = host.catalog();
        let entry = catalog.get(&id);
        entry.is_some_and(|entry| flag.is_none_or(|flag| entry.item.is(flag)))
    };
    wait("the first look", || is(&clone, None));
    let tree = desk.path("trees/tidepool/fix");
    let path = tree.to_str().expect("text");
    desk.git_in(&clone, &["worktree", "add", "-q", "-b", "fix", path]);
    wait("the worktree", || is(&tree, None));
    // Let the first look at it end, so that only the edit can tell.
    let known = || {
        dirty::flags()
            .get(path)
            .is_some_and(|known| known.changed.is_some())
    };
    wait("a first answer", known);
    fs::create_dir_all(tree.join("src/deep")).expect("a folder");
    fs::write(tree.join("src/deep/new.rs"), "").expect("written");
    wait("an edit", || is(&tree, Some("dirty")));
    fs::remove_dir_all(&tree).expect("removed");
    wait("it went", || !is(&tree, None));
}
