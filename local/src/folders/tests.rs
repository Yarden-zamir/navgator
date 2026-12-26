use super::*;
use crate::git::fixture::Desk;
use navgator_core::plugin::Event;
use serde_json::{json, Value};
use std::{fs, os::unix::fs::PermissionsExt};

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
    fn new(options: Value) -> Self {
        Self {
            folders: Folders::default(),
            options,
            items: BTreeMap::new(),
        }
    }

    fn ask(&mut self, changed: &[&Path], search: Option<&str>) -> Answer {
        let events = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&events);
        let sink = Sink::new(Cancel::default(), move |event| lock(&put).push(event));
        let changed = changed
            .iter()
            .map(|path| path.to_string_lossy().into_owned());
        let scan = Scan {
            source: "code".to_string(),
            options: self.options.clone(),
            changed: changed.collect(),
            search: search.map(str::to_string),
            ..Scan::default()
        };
        self.folders.scan(&scan, sink);
        let mut answer = Answer {
            put: Vec::new(),
            gone: 0,
            problem: None,
        };
        let mut done = false;
        for event in std::mem::take(&mut *lock(&events)) {
            match event {
                Event::Item(Batch::Put(items)) => {
                    for item in items {
                        answer.put.push(item.name.clone());
                        self.items.insert(item.id.clone(), item);
                    }
                }
                Event::Item(Batch::Gone(ids)) => {
                    answer.gone += ids.len();
                    for id in ids {
                        assert!(self.items.remove(&id).is_some(), "{id} was there");
                    }
                }
                Event::Item(_) => {}
                Event::Done(result) => {
                    assert!(!std::mem::replace(&mut done, true), "one end");
                    answer.problem = result.err();
                }
            }
        }
        assert!(done);
        answer
    }

    fn look(&mut self) -> Answer {
        self.ask(&[], None)
    }

    fn get(&self, path: &Path) -> &Item {
        let id = items::id(path);
        self.items.get(&id).unwrap_or_else(|| panic!("no {id}"))
    }

    /// `kind name` of everything, sorted.
    fn all(&self) -> Vec<String> {
        let mut all = self
            .items
            .values()
            .map(|item| format!("{} {}", item.kind, item.name))
            .collect::<Vec<_>>();
        all.sort();
        all
    }
}

#[test]
fn owners_are_groups_and_worktrees_belong_to_their_repo() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let container = desk.container_of("acorn/lantern");
    let beside = desk.path("code/acorn/tidepool.fix");
    let far = desk.path("elsewhere/far");
    for (path, branch) in [(&beside, "fix"), (&far, "far")] {
        let path = path.to_str().expect("text");
        desk.git_in(&clone, &["worktree", "add", "-q", "-b", branch, path]);
    }
    fs::create_dir_all(desk.path("code/acorn/drawings/old")).expect("a folder");
    fs::create_dir_all(desk.path("code/notes")).expect("a folder");
    fs::write(desk.path("code/notes/a.md"), "").expect("written");

    let mut host = Host::new(json!({ "path": desk.path("code") }));
    assert!(host.look().problem.is_none());
    assert_eq!(
        host.all(),
        [
            "folder drawings",
            "folder notes",
            "group acorn",
            "repo lantern",
            "repo tidepool",
            "worktree far",
            "worktree main",
            "worktree tidepool.fix",
        ]
    );
    let group = host.get(&desk.path("code/acorn"));
    assert_eq!(group.about.as_deref(), Some("2 repos, 1 other"));
    assert_eq!(group.same_as, ["git:github.com/acorn"]);
    assert_eq!(group.parent, None);

    let repo = host.get(&clone);
    assert_eq!(repo.parent, Some(items::id(&desk.path("code/acorn"))));
    assert_eq!(repo.prefix.as_deref(), Some("acorn/"));
    assert_eq!(repo.same_as, ["git:github.com/acorn/tidepool"]);
    assert_eq!(
        repo.url.as_deref(),
        Some("https://github.com/acorn/tidepool")
    );
    assert_eq!(repo.facts["layout"], "clone");
    assert_eq!(repo.facts["branch"], "main");
    assert_eq!(repo.facts["lang"], "Rust");
    assert!(repo.facts["files"]
        .split('\n')
        .any(|name| name == "Cargo.toml"));
    assert!(repo.changed.is_some() && repo.created.is_some());

    let repo = host.get(&container);
    assert_eq!(repo.facts["layout"], "bare");
    assert_eq!(
        repo.facts["checkout"],
        container.join("main").to_string_lossy()
    );
    assert_eq!(
        repo.facts["lang"], "Rust",
        "from the files of its main worktree"
    );
    let main = host.get(&container.join("main"));
    assert_eq!(
        main.url.as_deref(),
        Some("https://github.com/acorn/lantern/tree/main")
    );
    let repo_page = host.get(&clone).url.clone();
    for path in [&beside, &far] {
        let tree = host.get(path);
        assert_eq!(tree.parent, Some(items::id(&clone)));
        assert!(tree.same_as.is_empty(), "only the repo is the repo");
        // Nobody pushed the branch, but the repo is there.
        assert_eq!(tree.url, repo_page);
    }
}

#[test]
fn a_source_can_be_one_thing() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let container = desk.container_of("acorn/lantern");
    fs::create_dir_all(desk.path("downloads/a/b")).expect("a folder");
    fs::write(desk.path("downloads/x.txt"), "").expect("written");
    for (options, all) in [
        (json!({ "path": clone }), vec!["repo tidepool"]),
        (
            json!({ "path": desk.path("downloads") }),
            vec!["folder downloads"],
        ),
        (
            json!({ "path": desk.path("downloads/x.txt") }),
            vec!["file x.txt"],
        ),
        (
            json!({ "path": desk.path("code"), "depth": 0 }),
            vec!["folder code"],
        ),
        (
            json!({ "path": desk.path("downloads"), "depth": 1 }),
            vec!["folder a"],
        ),
        (
            json!({ "path": desk.path("code/acorn"), "hide": ["lan*"] }),
            vec!["repo tidepool"],
        ),
        // The repo is not in this source.
        (
            json!({ "path": container.join("main") }),
            vec!["worktree main"],
        ),
    ] {
        let mut host = Host::new(options.clone());
        assert!(host.look().problem.is_none(), "{options}");
        assert_eq!(host.all(), all, "{options}");
    }
}

#[test]
fn links_lead_there_once_and_never_around() {
    use std::os::unix::fs::symlink;
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let away = desk.path("away");
    fs::rename(&clone, &away).expect("moved");
    let code = desk.path("code");
    symlink(&away, code.join("acorn/linked")).expect("a link");
    symlink(&away, code.join("acorn/twice")).expect("a link");
    symlink(&code, code.join("acorn/around")).expect("a link");
    symlink(desk.path("."), code.join("acorn/above")).expect("a link");
    symlink(desk.path("nowhere"), code.join("acorn/broken")).expect("a link");
    let mut host = Host::new(json!({ "path": code }));
    assert!(host.look().problem.is_none());
    assert_eq!(host.all(), ["group acorn", "repo linked"]);
    assert_eq!(host.get(&away).prefix.as_deref(), Some("acorn/"));
}

#[test]
fn a_folder_that_cannot_be_read_keeps_what_it_had() {
    let desk = Desk::new();
    let locked = desk.clone_of("acorn/tidepool");
    let owner = locked.parent().expect("an owner").to_path_buf();
    let other = desk.clone_of("ferry/islands");
    let mut host = Host::new(json!({ "path": desk.path("code") }));
    host.look();
    let allow = |mode| fs::set_permissions(&owner, fs::Permissions::from_mode(mode));
    allow(0o000).expect("changed");
    fs::remove_dir_all(&other).expect("removed");
    let answer = host.look();
    allow(0o755).expect("changed");
    let problem = answer.problem.expect("it says so");
    assert!(problem.title.contains("acorn"), "{problem}");
    assert!(host.items.contains_key(&items::id(&locked)));
    assert!(
        !host.items.contains_key(&items::id(&other)),
        "this one is gone"
    );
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
    let mut host = Host::new(json!({ "path": desk.path("code") }));
    host.look();
    let answer = host.ask(&[&container], None);
    assert_eq!((answer.put.len(), answer.gone), (0, 0), "nothing new");
    let answer = host.ask(&[&desk.path("origin")], None);
    assert_eq!(answer.put.len(), 0, "not in this source");

    // A worktree comes. Only git's own folder says so.
    let near = container.join("reef");
    let path = near.to_str().expect("text");
    desk.git_in(&container, &["worktree", "add", "-q", "-b", "reef", path]);
    let answer = host.ask(&[&container.join(".bare/worktrees/reef")], None);
    assert_eq!(answer.put, ["reef"]);
    // It switches its branch.
    desk.git_in(&near, &["checkout", "-q", "-b", "tide"]);
    assert_eq!(host.ask(&[&near], None).put, ["reef"]);
    assert_eq!(host.get(&near).facts["branch"], "tide");
    // It goes.
    desk.git_in(&container, &["worktree", "remove", path]);
    let answer = host.ask(&[&near], None);
    assert_eq!((answer.put.len(), answer.gone), (0, 1));

    // A repo comes into a group, and an old one goes.
    let new = desk.clone_of("acorn/kettle");
    let answer = host.ask(&[&new], None);
    assert!(answer.put.contains(&"kettle".to_string()));
    fs::remove_dir_all(&clone).expect("removed");
    assert_eq!(host.ask(&[&clone], None).gone, 1);
    let mut fresh = Host::new(host.options.clone());
    fresh.look();
    assert_eq!(host.items, fresh.items, "as good as a full look");
}

#[test]
fn a_search_finds_branches_without_a_checkout() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let container = desk.container_of("ferry/lantern");
    desk.git_in(&clone, &["branch", "reef-local"]);
    let mut host = Host::new(json!({ "path": desk.path("code") }));
    assert!(
        host.ask(&[], Some("reef")).put.is_empty(),
        "nobody looked yet"
    );
    host.look();
    let mut find = |text: &str| {
        let mut found = host.ask(&[], Some(text)).put;
        found.sort();
        found
    };
    assert_eq!(find("reef"), ["feat/reef", "feat/reef", "reef-local"]);
    assert_eq!(find("tide reef"), ["feat/reef", "reef-local"]);
    assert_eq!(find("@ferry reef"), ["feat/reef"]);
    assert_eq!(find("reef !is:remote"), ["reef-local"]);
    assert_eq!(
        find("kind:branch @ferry"),
        ["feat/reef"],
        "main has a checkout"
    );
    assert!(find("tidepool").is_empty(), "that is a repo");
    assert!(find("re").is_empty(), "too short");
    let id = ItemId::new(format!("branch:{}#feat/reef", container.display()));
    let branch = &host.items[&id];
    assert_eq!(branch.parent, Some(items::id(&container)));
    assert_eq!(
        branch.url.as_deref(),
        Some("https://github.com/ferry/lantern/tree/feat/reef")
    );
}

#[test]
fn a_group_shows_its_projects() {
    let desk = Desk::new();
    desk.container_of("acorn/lantern");
    desk.clone_of("acorn/tidepool");
    let mut host = Host::new(json!({ "path": desk.path("code") }));
    host.look();
    let group = host.get(&desk.path("code/acorn")).clone();
    let show = |folders: &Folders| {
        let docs = Arc::new(Mutex::new(Vec::new()));
        let put = Arc::clone(&docs);
        let sink = Sink::new(Cancel::default(), move |event| {
            if let Event::Item(doc) = event {
                lock(&put).push(doc);
            }
        });
        folders.preview(&group, "summary", sink);
        let doc: Doc = lock(&docs).pop().expect("a preview");
        serde_json::to_string(&doc).expect("JSON")
    };
    let warm = show(&host.folders);
    assert!(
        warm.contains("2 repos") && warm.contains("1 worktree"),
        "{warm}"
    );
    assert_eq!(
        show(&Folders::default()),
        warm,
        "also before the first look"
    );
}

/// Someone keeps worktrees in one clone and forgot about an old second one.
#[test]
fn a_branch_belongs_to_the_clone_with_the_worktrees() {
    let desk = Desk::new();
    let old = desk.clone_of("acorn/tidepool");
    desk.git_in(&old, &["branch", "feat/reef", "origin/feat/reef"]);
    desk.git_in(&old, &["branch", "only-old"]);
    let copy = old.with_file_name("tidepool-copy");
    fs::rename(&old, &copy).expect("moved");
    let home = desk.container_of("acorn/tidepool");
    let mut host = Host::new(json!({ "path": desk.path("code") }));
    host.look();
    let mut parents = |text: &str| {
        host.ask(&[], Some(text));
        let all = host.items.values();
        let all = all.filter(|item| item.kind == "branch");
        let all = all.map(|item| (item.name.clone(), item.parent.clone().expect("a repo")));
        let found = all.collect::<Vec<_>>();
        host.items.retain(|_, item| item.kind != "branch");
        found
    };
    let of = |name: &str, repo: &Path| (name.to_string(), items::id(repo));
    assert_eq!(parents("reef"), [of("feat/reef", &home)]);
    // What only the old one has is still there, and so is a clear wish.
    assert_eq!(parents("only-old"), [of("only-old", &copy)]);
    assert_eq!(parents("@tidepool-copy reef"), [of("feat/reef", &copy)]);

    // Open in the one, so there is nothing to open in the other, whatever the
    // folder is called.
    let main = home.join("main");
    desk.git_in(&main, &["checkout", "-q", "feat/reef"]);
    let mut host = Host::new(json!({ "path": desk.path("code") }));
    host.look();
    assert!(host.ask(&[], Some("reef")).put.is_empty());
}
