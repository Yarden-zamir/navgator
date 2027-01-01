use super::*;
use crate::{dice::cases, git::fixture::Desk};
use navgator_core::memory::hear;
use serde_json::{json, Value};

/// A plugin and what the host would have after its answers.
struct Host {
    folders: Folders,
    options: Value,
    items: BTreeMap<ItemId, Item>,
}

impl Host {
    /// It looked at everything once, and then once more.
    fn new(options: Value) -> (Self, Result<(), Problem>) {
        let mut host = Self { folders: Folders::default(), options, items: BTreeMap::new() };
        let _ = host.ask(&[], None);
        let (_, end) = host.ask(&[], None);
        (host, end)
    }

    /// With the folder `code` as its source.
    fn of(desk: &Desk) -> Self {
        let (host, end) = Self::new(json!({ "path": desk.path("code") }));
        end.expect("it sees everything");
        host
    }

    /// The names of what came.
    fn ask(&mut self, changed: &[PathBuf], search: Option<&str>) -> (String, Result<(), Problem>) {
        let scan = Scan {
            source: "code".to_string(),
            options: self.options.clone(),
            changed: changed.iter().map(|path| path.to_string_lossy().into_owned()).collect(),
            ..Scan::default()
        };
        let heard = hear(&Cancel::default(), |sink| match search {
            Some(text) => self.folders.search(&scan, text, sink),
            None => self.folders.scan(&scan, sink),
        });
        let (mut names, end) = (Vec::new(), heard.end().clone());
        for batch in heard.items {
            match batch {
                Batch::Put(items) => {
                    names.extend(items.iter().map(|item| item.name.clone()));
                    self.items.extend(items.into_iter().map(|item| (item.id.clone(), item)));
                }
                Batch::Gone(ids) => {
                    for id in ids {
                        assert!(self.items.remove(&id).is_some(), "{id} was there");
                    }
                }
                _ => {}
            }
        }
        names.sort();
        (names.join(" "), end)
    }

    fn get(&self, path: &Path) -> &Item {
        &self.items[&items::id(path)]
    }

    /// `kind name` of everything, sorted.
    fn all(&self) -> String {
        let all = self.items.values().map(|item| format!("{} {}", item.kind, item.name));
        all.collect::<BTreeSet<_>>().into_iter().collect::<Vec<_>>().join(", ")
    }
}

// spec: docs/specs/checkouts.md#11
// spec: docs/specs/items.md#3
#[test]
fn owners_are_groups_and_worktrees_belong_to_their_repo() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let main = desk.container_of("acorn/lantern").join("main");
    // Links lead there once, and never around.
    desk.sh(
        "code/acorn",
        "mkdir -p drawings/old ../notes; touch ../notes/a.md
        mv tidepool ../../away; ln -s ../../away tidepool; ln -s ../../away twice
        ln -s .. around; ln -s ../.. above; ln -s nowhere broken
        cd tidepool; git worktree add -qb fix \"$OLDPWD/fix\"; git worktree add -qb far ../far",
    );
    let clone = (desk.path("away"), clone).0;
    let host = Host::of(&desk);
    let all = "folder drawings, folder notes, group acorn, repo lantern, repo tidepool, \
               worktree far, worktree fix, worktree main";
    assert_eq!(host.all(), all);
    let page = "https://github.com/acorn";
    let (code, there) =
        (desk.path("code/acorn"), |name: &str| format!("git:github.com/acorn{name}"));
    for (path, parent, prefix, url, same, facts) in [
        (
            &code,
            None,
            None,
            None,
            vec![there("")],
            [("branch", None), ("layout", None), ("lang", None)],
        ),
        (
            &clone,
            Some(&code),
            Some("acorn/"),
            Some("/tidepool"),
            vec![there("/tidepool"), "branch:github.com/acorn/tidepool#main".into()],
            [("branch", Some("main")), ("layout", Some("clone")), ("lang", Some("Rust"))],
        ),
        (
            &desk.path("code/acorn/lantern"),
            Some(&code),
            Some("acorn/"),
            Some("/lantern"),
            vec![there("/lantern")],
            [("branch", None), ("layout", Some("bare")), ("checkout", main.to_str())],
        ),
        (
            &main,
            Some(&desk.path("code/acorn/lantern")),
            None,
            Some("/lantern/tree/main"),
            vec!["branch:github.com/acorn/lantern#main".into()],
            [("branch", Some("main")), ("layout", None), ("lang", Some("Rust"))],
        ),
        // Nobody pushed the branch, but the repo is there.
        (
            &desk.path("far"),
            Some(&clone),
            None,
            Some("/tidepool"),
            vec!["branch:github.com/acorn/tidepool#far".into()],
            [("branch", Some("far")), ("layout", None), ("lang", Some("Rust"))],
        ),
    ] {
        let item = host.get(path);
        assert_eq!(item.parent, parent.map(|path| items::id(path)), "{}", item.id);
        assert_eq!(item.prefix.as_deref(), prefix, "{}", item.id);
        assert_eq!(item.url, url.map(|end| format!("{page}{end}")), "{}", item.id);
        assert_eq!(item.same_as, same.iter().map(|name| &**name).collect::<Vec<_>>());
        for (key, value) in facts {
            assert_eq!(item.fact(key), value, "{key} of {}", item.id);
        }
        // The worktrees of a bare repo say when something changed.
        assert_eq!(
            (item.changed.is_some(), item.created.is_some()),
            (!path.ends_with("lantern"), true)
        );
    }
    assert_eq!(host.get(&code).about.as_deref(), Some("2 repos, 1 other"));
    assert!(host.get(&clone).facts["files"].split('\n').any(|name| name == "Cargo.toml"));

    let show = |folders: &Folders| {
        let heard =
            hear(&Cancel::default(), |sink| folders.preview(host.get(&code), "summary", sink));
        serde_json::to_string(&heard.last().expect("a preview")).expect("JSON")
    };
    let warm = show(&host.folders);
    for part in ["2 repos", "3 worktrees", "1 folder", "2 worktrees · "] {
        assert!(warm.contains(part), "{part}: {warm}");
    }
    assert_eq!(show(&Folders::default()), warm, "also before the first look");
}

#[test]
fn a_source_can_be_one_thing_and_its_files_tell_the_language() {
    let desk = Desk::new();
    desk.clone_of("acorn/tidepool");
    desk.container_of("acorn/lantern");
    desk.sh(".", "mkdir -p downloads/a/b/c odd/node_modules/a odd/.cache/b; touch downloads/x.txt; git init -q odd/.github");
    for (path, more, all, lang) in [
        ("code/acorn/tidepool", json!({}), "repo tidepool", Some("Rust")),
        ("downloads", json!({}), "folder downloads", None),
        ("downloads/x.txt", json!({}), "file x.txt", None),
        ("code", json!({ "depth": 0 }), "folder code", None),
        ("downloads", json!({ "depth": 1 }), "folder a", None),
        ("code/acorn", json!({ "hide": ["lan*"] }), "repo tidepool", None),
        ("code", json!({ "hide": [desk.path("code/*/l*n")] }), "group acorn, repo tidepool", None),
        // A repo can have any name, and the others are no project of anyone.
        ("odd", json!({ "depth": 2 }), "repo .github", None),
        // The repo is not in this source.
        ("code/acorn/lantern/main", json!({}), "worktree main", Some("Rust")),
        ("package.json", json!({}), "folder package.json", Some("JavaScript")),
        ("package.json tsconfig.json", json!({}), "", Some("TypeScript")),
        ("deno.json", json!({}), "", Some("TypeScript")),
        ("build.gradle.kts", json!({}), "", Some("Kotlin")),
        ("Tide.xcodeproj notes.md", json!({}), "", Some("Swift")),
        ("Cargo.toml package.json", json!({}), "", None),
    ] {
        let folder = desk.path(path);
        if !folder.exists() {
            desk.sh(".", &format!("mkdir '{path}'; cd '{path}'; touch {path}"));
        }
        let mut options = more;
        options["path"] = json!(folder);
        let (host, end) = Host::new(options);
        assert_eq!(end, Ok(()), "{path}");
        assert!(all.is_empty() || host.all() == all, "{path}: {}", host.all());
        let item = host.items.get(&items::id(&folder));
        assert_eq!(item.and_then(|item| item.fact("lang")), lang, "{path}");
    }
    for (options, part) in [
        (json!({}), "path"),
        (json!({ "path": "code" }), "~/"),
        (json!({ "path": "~/code", "deep": 2 }), "deep"),
        (json!({ "path": desk.path("nowhere") }), "There is no"),
    ] {
        let problem = Host::new(options).1.expect_err("a mistake");
        assert!(problem.to_string().contains(part), "{problem}");
        assert_eq!(problem.fixes.len(), usize::from(part == "There is no"));
    }
}

/// Whatever happens on the disk, a look at what changed finds what a look at all
/// of it finds.
#[test]
fn a_small_look_is_as_good_as_a_full_one() {
    cases(4, |dice| {
        let desk = Desk::new();
        desk.clone_of("acorn/tidepool");
        desk.container_of("acorn/lantern");
        desk.sh("code", "mkdir -p notes/old");
        let mut host = Host::of(&desk);
        for step in 0..8 {
            let (at, script, small) = *dice.pick(&[
                (
                    "acorn/lantern/.bare/worktrees/reef",
                    "git --git-dir ../.. worktree add -qb b$N ../reef",
                    true,
                ),
                ("acorn/lantern/main", "git checkout -qb b$N", true),
                ("acorn/tidepool/.git", "cd ..; git checkout -qb b$N; save $N", true),
                ("acorn/lantern/reef", "cd ../main; git worktree remove -f ../reef", true),
                ("acorn/new$N", "git init -q", false),
                ("acorn/tidepool", "cd ..; mv tidepool gone$N; mkdir tidepool", false),
                ("notes/new$N", "touch x", false),
                ("notes", "git init -q", false),
                ("elsewhere", "touch x", false),
            ]);
            let path = desk.path("code").join(at.replace("$N", &step.to_string()));
            let at_it = format!("N={step}; cd {0} 2>/dev/null", path.display());
            let make = if small { "true" } else { "mkdir -p" };
            let script = format!(
                "{make} {} && {at_it} && {{ {script}; }} 2>/dev/null || true",
                path.display()
            );
            desk.sh(".", &script);
            let (put, end) = host.ask(std::slice::from_ref(&path), None);
            assert_eq!(end, Ok(()));
            assert_eq!(host.items, Host::of(&desk).items, "step {step}: {at}");
            if small && path.exists() {
                assert!(put.split(' ').count() < host.items.len(), "only what is new: {put}");
                assert_eq!(host.ask(&[path], None).0, "", "nothing new");
            }
        }
    });
}

#[test]
fn a_folder_that_cannot_be_read_keeps_what_it_had() {
    let desk = Desk::new();
    let [locked, other] = ["acorn/tidepool", "ferry/islands"].map(|name| desk.clone_of(name));
    let mut host = Host::of(&desk);
    desk.sh("code", "chmod 0 acorn; rm -rf ferry/islands");
    let problem = host.ask(&[], None).1;
    desk.sh("code", "chmod 755 acorn");
    assert!(problem.expect_err("it says so").title.contains("acorn"));
    assert!(host.items.contains_key(&items::id(&locked)));
    assert!(!host.items.contains_key(&items::id(&other)), "this one is gone");
    let group = host.get(&desk.path("code/acorn"));
    assert!(group.is("unreadable") && group.about.is_some());
}

#[test]
fn a_search_finds_branches_without_a_checkout() {
    let desk = Desk::new();
    let clone = desk.clone_of("acorn/tidepool");
    let container = desk.container_of("ferry/lantern");
    // Someone keeps worktrees in one clone and forgot about an old second one.
    let home = desk.container_of("acorn/old");
    desk.sh(
        "code/acorn",
        "git -C tidepool branch reef-local; git clone -q old/.bare aged; cd aged
        git remote set-url origin https://github.com/acorn/old.git; git branch only-aged",
    );
    let aged = desk.path("code/acorn/aged");
    let mut host = Host::of(&desk);
    for (text, found) in [
        (
            "reef",
            vec![
                (&home, "feat/reef"),
                (&clone, "feat/reef"),
                (&container, "feat/reef"),
                (&clone, "reef-local"),
            ],
        ),
        ("tide reef", vec![(&clone, "feat/reef"), (&clone, "reef-local")]),
        ("@ferry reef", vec![(&container, "feat/reef")]),
        ("reef !is:remote", vec![(&clone, "reef-local")]),
        // `main` has a checkout.
        ("kind:branch @ferry", vec![(&container, "feat/reef")]),
        // What only the old one has is still there.
        ("only-aged", vec![(&aged, "only-aged")]),
        // That is a repo, and this is too short.
        ("tidepool", vec![]),
        ("re", vec![]),
    ] {
        host.items.retain(|_, item| item.kind != kind::BRANCH);
        host.ask(&[], Some(text)).1.expect("it searches");
        let branches = host.items.values().filter(|item| item.kind == kind::BRANCH);
        let mut branches =
            branches.map(|item| (item.parent.clone(), &*item.name)).collect::<Vec<_>>();
        let mut found =
            found.iter().map(|(repo, name)| (Some(items::id(repo)), *name)).collect::<Vec<_>>();
        branches.sort();
        found.sort();
        assert_eq!(branches, found, "{text}");
    }
    host.ask(&[], Some("@ferry reef")).1.expect("it searches");
    let id = ItemId::new(format!("branch:{}#feat/reef", container.display()));
    let page = "https://github.com/ferry/lantern/tree/feat/reef";
    assert_eq!(host.items[&id].url.as_deref(), Some(page));
    // Open in the one, so there is nothing to open in the other.
    desk.sh(home.join("main"), "git checkout -q feat/reef");
    assert_eq!(Host::of(&desk).ask(&[], Some("old reef")).0, "");
}
