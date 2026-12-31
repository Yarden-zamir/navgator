use super::*;
use crate::{folders::Folders, git::fixture::Desk, world::Mac};
use navgator_core::{
    catalog::{self, Marks},
    host::Host,
    item::Item,
    world::{Place, World},
};
use navgator_product::PRODUCT;

fn list(items: &[(&str, &str)]) -> Catalog {
    let item = |(path, kind): &(&str, &str)| Item::new(ItemId::path(path), kind, *path);
    let items = items.iter().map(item).collect::<Vec<_>>();
    catalog::build(items.iter().map(|one| ("code", one)), &Marks::new(), &[], 0)
}

// spec: docs/specs/freshness.md#6
#[test]
fn only_what_changes_an_item_counts() {
    let catalog = list(&[
        ("/code/acorn", kind::GROUP),
        ("/code/acorn/tide", kind::REPO),
        ("/code/acorn/lantern", kind::REPO),
        ("/code/acorn/lantern/main", kind::WORKTREE),
        ("/code/naked.git", kind::REPO),
        ("/code/notes", kind::FOLDER),
    ]);
    let same = "the path itself";
    for (path, to) in [
        // git
        ("/code/acorn/tide/.git", same),
        ("/code/acorn/tide/.git/logs", "/code/acorn/tide/.git"),
        ("/code/acorn/tide/.git/logs/refs/heads", ""),
        ("/code/acorn/tide/.git/objects/1f", ""),
        ("/code/acorn/tide/.git/refs/remotes/origin", ""),
        ("/code/acorn/lantern/.bare/worktrees/x", "/code/acorn/lantern/.bare"),
        ("/code/naked.git/worktrees/x", same),
        // files
        ("/code/acorn/tide/src", ""),
        ("/code/acorn/tide", same),
        ("/code/acorn/lantern/main/target/debug", ""),
        ("/code/acorn/tide/target/test/.git", ""),
        ("/code/notes/deep", ""),
        // new things
        ("/code/acorn", same),
        ("/code/acorn/new/.git", same),
        ("/code/notes/new/.git", same),
        ("/code/ferry", same),
    ] {
        let found = relevant(Path::new(path), &catalog).unwrap_or_default();
        assert_eq!(found, Path::new(if to == same { path } else { to }), "{path}");
    }
}

// spec: docs/specs/freshness.md#6
/// When the system loses count inside a checkout, nothing else is in question.
#[test]
fn an_edit_belongs_to_its_checkout() {
    let catalog = list(&[
        ("/code", kind::GROUP),
        ("/code/tide", kind::REPO),
        ("/code/tide/fix", kind::WORKTREE),
    ]);
    for (path, checkout, inside) in [
        ("/code/tide", Some("/code/tide"), false),
        ("/code/tide/src/deep", Some("/code/tide"), true),
        ("/code/tide/fix/.github", Some("/code/tide/fix"), true),
        ("/code/tide/fix/target/debug", None, true),
        ("/code/tide/node_modules", None, true),
        ("/code/tide/.git", None, false),
        ("/code/new", None, false),
        ("/code", None, false),
    ] {
        assert_eq!(edited(Path::new(path), &catalog).as_deref(), checkout, "{path}");
        assert_eq!(is_inside(Path::new(path), &catalog), inside, "{path}");
    }
}

/// The whole way: a real disk, the real plugins and the host.
struct Running {
    host: Arc<Host>,
    flags: Arc<Flags>,
}

fn config(folder: &Path) -> String {
    format!("[[sources]]\nplugin = \"folders\"\npath = {folder:?}\n")
}

fn start_on(desk: &Desk) -> Running {
    let place = |name: &str| desk.path("home").join(name);
    let world = Arc::new(Mac::at(
        &PRODUCT,
        crate::first::text,
        desk.path("."),
        place("config"),
        place("user"),
        place("cache"),
    ));
    let text = config(&desk.path("code"));
    world.write(Place::Config, "config.toml", &text).expect("written");
    let flags = Arc::<Flags>::default();
    let host = Host::start(world, vec![Arc::new(Folders::new(Arc::clone(&flags)))]);
    host.follow();
    Running { host, flags }
}

impl Running {
    /// What the list says about something on the disk.
    fn says(&self, path: &Path, is: impl Fn(&Item) -> bool) -> bool {
        let id = ItemId::path(&path.to_string_lossy());
        self.host.catalog().get(&id).is_some_and(|entry| is(&entry.item))
    }

    fn has(&self, path: &Path) -> bool {
        self.says(path, |_| true)
    }

    fn is_dirty(&self, path: &Path) -> bool {
        self.says(path, |item| item.is(flag::DIRTY))
    }
}

pub(super) fn wait(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn the_host_follows_the_disk() {
    let desk = Desk::new();
    let bare = desk.container_of("acorn/lantern");
    let mac = start_on(&desk);
    let source = || mac.host.catalog().sources[0].clone();
    wait("the first look", || !source().loading && mac.has(&bare));

    let tree = bare.join("reef");
    desk.git(&bare, "worktree add -q -b reef ../reef");
    wait("a new worktree", || mac.has(&tree));
    desk.git(&tree, "checkout -q -b tide");
    wait("another branch", || mac.says(&tree, |item| item.facts["branch"] == "tide"));
    let main = bare.join("main");
    desk.write(main.join("deep/er/new.txt"), "");
    wait("an edit deep inside", || mac.is_dirty(&main));
    // A look while git still made it can have said so, and not for long.
    wait("only that one", || !mac.is_dirty(&tree));
    let clone = desk.clone_of("ferry/kettle");
    wait("a new owner with a new repo", || mac.has(&clone));
    desk.remove(&tree);
    wait("a worktree that went", || !mac.has(&tree));

    // Another config watches another folder.
    let other = desk.folder("other");
    mac.host.write_config(&config(&other)).expect("valid");
    wait("the old source went", || !mac.has(&clone));
    desk.git(&other, "init -q islands");
    wait("a repo in the new source", || mac.has(&other.join("islands")));

    // A disk goes and comes back, with something new on it.
    desk.rename("other", "away");
    wait("the problem", || source().problem.is_some());
    assert!(mac.has(&other.join("islands")), "the list stays");
    desk.git("away", "init -q tide");
    desk.rename("away", "other");
    wait("the new one", || mac.has(&other.join("tide")) && source().problem.is_none());
    desk.git(&other, "init -q later");
    wait("it is watched again", || mac.has(&other.join("later")));

    // Another folder takes its name at once, so the source never goes.
    desk.git(".", "init -q spare/fresh");
    desk.rename("other", "gone");
    desk.rename("spare", "other");
    wait("the new folder", || mac.has(&other.join("fresh")) && !mac.has(&other.join("later")));
    desk.git(&other, "init -q after");
    wait("a change in the new folder", || mac.has(&other.join("after")));
}

/// `worktrees = "~/trees/{name}/{branch}"` puts them outside of every source.
#[test]
fn a_worktree_outside_of_the_source_is_followed_too() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let mac = start_on(&desk);
    wait("the first look", || mac.has(&clone));
    let tree = desk.path("trees/tidepool/fix");
    desk.git(&clone, &format!("worktree add -q -b fix {}", tree.display()));
    wait("the worktree", || mac.has(&tree));
    // Let the first look at it end, so that only the edit can tell.
    let known = || mac.flags.get(&tree.to_string_lossy());
    wait("a first answer", || known().is_some_and(|known| known.changed.is_some()));
    desk.write(tree.join("src/deep/new.rs"), "");
    wait("an edit", || mac.is_dirty(&tree));
    desk.remove(&tree);
    wait("it went", || !mac.has(&tree));
}
