use super::*;
use crate::git::fixture::{Desk, Project};
use navgator_core::memory::hear;
use serde_json::{json, Value};
use std::{fs, os::unix::fs::symlink};

/// A plugin and what the host would have after its answers.
struct Host {
    folders: Folders,
    options: Value,
    items: BTreeMap<ItemId, Item>,
}

struct Answer {
    put: Vec<String>,
    gone: usize,
    problem: Option<Problem>,
}

impl Host {
    /// It looked at everything once.
    fn new(options: Value) -> Self {
        let mut host = Self { folders: Folders::default(), options, items: BTreeMap::new() };
        host.look();
        host
    }

    /// With the folder `code` as its source.
    fn of(desk: &Desk) -> Self {
        Self::new(json!({ "path": desk.path("code") }))
    }

    fn ask(&mut self, changed: &[&Path], search: Option<&str>) -> Answer {
        let changed = changed.iter().map(|path| path.to_string_lossy().into_owned());
        let scan = Scan {
            source: "code".to_string(),
            options: self.options.clone(),
            changed: changed.collect(),
            ..Scan::default()
        };
        let heard = hear(&Cancel::default(), |sink| match search {
            Some(text) => self.folders.search(&scan, text, sink),
            None => self.folders.scan(&scan, sink),
        });
        let problem = heard.end().clone().err();
        let mut answer = Answer { put: Vec::new(), gone: 0, problem };
        for batch in heard.items {
            match batch {
                Batch::Put(items) => {
                    answer.put.extend(items.iter().map(|item| item.name.clone()));
                    self.items.extend(items.into_iter().map(|item| (item.id.clone(), item)));
                }
                Batch::Gone(ids) => {
                    answer.gone += ids.len();
                    for id in ids {
                        assert!(self.items.remove(&id).is_some(), "{id} was there");
                    }
                }
                _ => {}
            }
        }
        answer.put.sort();
        answer
    }

    fn look(&mut self) -> Answer {
        self.ask(&[], None)
    }

    fn get(&self, path: &Path) -> &Item {
        &self.items[&items::id(path)]
    }

    /// `kind name` of everything, sorted.
    fn all(&self) -> Vec<String> {
        let all = self.items.values().map(|item| format!("{} {}", item.kind, item.name));
        let mut all = all.collect::<Vec<_>>();
        all.sort();
        all
    }
}

// spec: docs/specs/checkouts.md#11
// spec: docs/specs/items.md#3
#[test]
fn owners_are_groups_and_worktrees_belong_to_their_repo() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let container = desk.container_of("acorn/lantern");
    desk.git(&clone, "worktree add -q -b fix ../tidepool.fix");
    desk.git(&clone, "worktree add -q -b far ../../../elsewhere/far");
    desk.folder("code/acorn/drawings/old");
    desk.write("code/notes/a.md", "");

    let mut host = Host::of(&desk);
    assert!(host.look().problem.is_none());
    let all = "folder drawings, folder notes, group acorn, repo lantern, repo tidepool, \
               worktree far, worktree main, worktree tidepool.fix";
    assert_eq!(host.all().join(", "), all);
    let group = host.get(&desk.path("code/acorn"));
    assert_eq!(group.about.as_deref(), Some("2 repos, 1 other"));
    assert_eq!(group.same_as, ["git:github.com/acorn"]);
    assert_eq!(group.parent, None);

    let page = Some("https://github.com/acorn/tidepool");
    let repo = host.get(&clone);
    assert_eq!(repo.parent.as_ref(), Some(&group.id));
    assert_eq!(repo.prefix.as_deref(), Some("acorn/"));
    let names = ["git:github.com/acorn/tidepool", "branch:github.com/acorn/tidepool#main"];
    assert_eq!(repo.same_as, names);
    assert_eq!(repo.url.as_deref(), page);
    assert_eq!((&*repo.facts["layout"], &*repo.facts["branch"]), ("clone", "main"));
    assert!(repo.facts["files"].split('\n').any(|name| name == "Cargo.toml"));
    assert!(repo.changed.is_some() && repo.created.is_some());

    let main = container.join("main");
    let repo = host.get(&container);
    assert_eq!(
        (&*repo.facts["layout"], &*repo.facts["checkout"]),
        ("bare", &*main.to_string_lossy())
    );
    assert_eq!(repo.facts["lang"], "Rust", "from the files of its main worktree");
    let main_page = "https://github.com/acorn/lantern/tree/main";
    assert_eq!(host.get(&main).url.as_deref(), Some(main_page));
    for path in ["code/acorn/tidepool.fix", "elsewhere/far"] {
        let tree = host.get(&desk.path(path));
        assert_eq!(tree.parent, Some(items::id(&clone)));
        assert!(
            tree.same_as.iter().all(|name| !name.starts_with("git:")),
            "only the repo is the repo"
        );
        // Nobody pushed the branch, but the repo is there.
        assert_eq!(tree.url.as_deref(), page);
    }
}

#[test]
fn the_files_tell_the_language_when_they_leave_no_doubt() {
    let desk = Desk::new();
    for (names, lang) in [
        ("package.json", Some("JavaScript")),
        ("package.json tsconfig.json", Some("TypeScript")),
        ("deno.json", Some("TypeScript")),
        ("build.gradle.kts", Some("Kotlin")),
        ("Tide.xcodeproj notes.md", Some("Swift")),
        ("Cargo.toml package.json", None),
        ("notes.md", None),
    ] {
        let folder = desk.folder(names);
        for name in names.split(' ') {
            desk.write(folder.join(name), "");
        }
        let host = Host::new(json!({ "path": folder }));
        assert_eq!(host.get(&folder).fact("lang"), lang, "{names}");
    }
}

#[test]
fn a_source_can_be_one_thing() {
    let desk = Desk::new();
    desk.clone_of("acorn/tidepool");
    desk.container_of("acorn/lantern");
    desk.folder("downloads/a/b");
    desk.write("downloads/x.txt", "");
    for (path, more, all) in [
        ("code/acorn/tidepool", json!({}), "repo tidepool"),
        ("downloads", json!({}), "folder downloads"),
        ("downloads/x.txt", json!({}), "file x.txt"),
        ("code", json!({ "depth": 0 }), "folder code"),
        ("downloads", json!({ "depth": 1 }), "folder a"),
        ("code/acorn", json!({ "hide": ["lan*"] }), "repo tidepool"),
        // The repo is not in this source.
        ("code/acorn/lantern/main", json!({}), "worktree main"),
    ] {
        let mut options = more;
        options["path"] = json!(desk.path(path));
        let mut host = Host::new(options);
        assert!(host.look().problem.is_none(), "{path}");
        assert_eq!(host.all(), [all], "{path}");
    }
}

// spec: docs/specs/checkouts.md#11
#[test]
fn links_lead_there_once_and_never_around() {
    let desk = Desk::new();
    desk.clone_of("acorn/tidepool");
    desk.rename("code/acorn/tidepool", "away");
    for (name, to) in [
        ("linked", "away"),
        ("twice", "away"),
        ("around", "code"),
        ("above", "."),
        ("broken", "nowhere"),
    ] {
        symlink(desk.path(to), desk.path("code/acorn").join(name)).expect("a link");
    }
    let mut host = Host::of(&desk);
    assert!(host.look().problem.is_none());
    assert_eq!(host.all(), ["group acorn", "repo linked"]);
    assert_eq!(host.get(&desk.path("away")).prefix.as_deref(), Some("acorn/"));
}

#[test]
fn a_folder_that_cannot_be_read_keeps_what_it_had() {
    let desk = Desk::new();
    let locked = desk.clone_of("acorn/tidepool");
    let other = desk.clone_of("ferry/islands");
    let owner = desk.path("code/acorn");
    let mut host = Host::of(&desk);
    let allow = |mode| {
        let mode = std::os::unix::fs::PermissionsExt::from_mode(mode);
        fs::set_permissions(&owner, mode).expect("changed");
    };
    allow(0o000);
    desk.remove(&other);
    let answer = host.look();
    allow(0o755);
    assert!(answer.problem.expect("it says so").title.contains("acorn"));
    assert!(host.items.contains_key(&items::id(&locked)));
    assert!(!host.items.contains_key(&items::id(&other)), "this one is gone");
    let group = host.get(&owner);
    assert!(group.is("unreadable") && group.about.is_some());

    let mut host = Host::new(json!({ "path": desk.path("nowhere") }));
    let problem = host.look().problem.expect("no folder");
    assert!(problem.title.starts_with("There is no"), "{problem}");
    assert_eq!(problem.fixes[0].id, Command::Sources.id());
}

#[test]
fn a_small_look_finds_what_changed() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let container = desk.container_of("acorn/lantern");
    let mut host = Host::of(&desk);
    let mut finds = |changed: &Path, put: &[&str], gone: usize| {
        let answer = host.ask(&[changed], None);
        assert_eq!(
            (answer.put, answer.gone),
            (put.iter().map(|name| name.to_string()).collect(), gone)
        );
    };
    finds(&container, &[], 0);
    finds(&desk.path("origin"), &[], 0);

    // A worktree comes. Only git's own folder says so.
    let near = container.join("reef");
    desk.git(&container, "worktree add -q -b reef ../reef");
    finds(&container.join(".bare/worktrees/reef"), &["reef"], 0);
    desk.git(&near, "checkout -q -b tide");
    finds(&near, &["reef"], 0);
    desk.git(&container, "worktree remove ../reef");
    finds(&near, &[], 1);

    // A repo comes into a group, and an old one goes.
    let new = desk.clone_of("acorn/kettle");
    finds(&new, &["acorn", "kettle", "lantern", "main", "tidepool"], 0);
    desk.remove(&clone);
    finds(&clone, &["acorn", "kettle", "lantern", "main"], 1);
    assert_eq!(host.items, Host::of(&desk).items, "as good as a full look");
}

#[test]
fn a_search_finds_branches_without_a_checkout() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let container = desk.container_of("ferry/lantern");
    desk.git(&clone, "branch reef-local");
    let mut host = Host::of(&desk);
    for (text, found) in [
        ("reef", "feat/reef feat/reef reef-local"),
        ("tide reef", "feat/reef reef-local"),
        ("@ferry reef", "feat/reef"),
        ("reef !is:remote", "reef-local"),
        // `main` has a checkout.
        ("kind:branch @ferry", "feat/reef"),
        // That is a repo.
        ("tidepool", ""),
        // Too short.
        ("re", ""),
    ] {
        assert_eq!(host.ask(&[], Some(text)).put.join(" "), found, "{text}");
    }
    let id = ItemId::new(format!("branch:{}#feat/reef", container.display()));
    let branch = &host.items[&id];
    assert_eq!(branch.parent, Some(items::id(&container)));
    assert_eq!(branch.url.as_deref(), Some("https://github.com/ferry/lantern/tree/feat/reef"));
}

#[test]
fn a_group_shows_its_projects() {
    let desk = Desk::new();
    desk.container_of("acorn/lantern");
    desk.clone_of("acorn/tidepool");
    let host = Host::of(&desk);
    let group = host.get(&desk.path("code/acorn"));
    let show = |folders: &Folders| {
        let heard = hear(&Cancel::default(), |sink| folders.preview(group, "summary", sink));
        serde_json::to_string(&heard.last().expect("a preview")).expect("JSON")
    };
    let warm = show(&host.folders);
    assert!(warm.contains("2 repos") && warm.contains("1 worktree"), "{warm}");
    assert_eq!(show(&Folders::default()), warm, "also before the first look");
}

/// Someone keeps worktrees in one clone and forgot about an old second one.
#[test]
fn a_branch_belongs_to_the_clone_with_the_worktrees() {
    let at = Project::new();
    at.git("branch feat/reef origin/feat/reef");
    at.git("branch only-old");
    // Its name comes first in the list.
    let copy = at.desk.path("code/acorn/old");
    at.desk.rename(&at.path, &copy);
    let home = at.desk.container_of("acorn/tidepool");
    // What only the old one has is still there, and so is a clear wish.
    for (text, branch, repo) in [
        ("reef", "feat/reef", &home),
        ("only-old", "only-old", &copy),
        ("@old reef", "feat/reef", &copy),
    ] {
        let mut host = Host::of(&at.desk);
        assert_eq!(host.ask(&[], Some(text)).put, [branch], "{text}");
        let found = host.items.values().find(|item| item.kind == kind::BRANCH);
        assert_eq!(found.expect("a branch").parent, Some(items::id(repo)), "{text}");
    }
    // Open in the one, so there is nothing to open in the other, whatever the
    // folder is called.
    at.desk.git(home.join("main"), "checkout -q feat/reef");
    assert!(Host::of(&at.desk).ask(&[], Some("reef")).put.is_empty());
}
