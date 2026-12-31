//! Binds the specs to the code (docs/specs/README.md), and checks the rules of
//! the code that no other test can see.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

const ANCHOR: &str = "// spec: docs/specs/";
const PARTS: &[&str] = &["engine", "launcher", "demo"];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the repo")
}

fn files(folder: &Path, end: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).expect("a folder").map(|entry| entry.expect("readable")) {
        let path = entry.path();
        match path.is_dir() {
            true if entry.file_name() != "target" => found.extend(files(&path, end)),
            false if path.extension().is_some_and(|have| have == end) => found.push(path),
            _ => {}
        }
    }
    found.sort();
    found
}

/// Each source file, by its place in the repo.
fn sources() -> Vec<(String, String)> {
    let root = root();
    let all = PARTS.iter().flat_map(|name| files(&root.join(name), "rs"));
    let read = |path: PathBuf| {
        let place = path.strip_prefix(&root).expect("in the repo").to_string_lossy().into_owned();
        (place, fs::read_to_string(path).expect("a text"))
    };
    all.map(read).collect()
}

/// What runs for the user: without the tests, and without words about it.
fn code(text: &str) -> String {
    let code = text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default().lines();
    code.filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

fn is_test(place: &str) -> bool {
    place.contains("/tests/") || place.ends_with("tests.rs")
}

struct Spec {
    state: String,
    /// The engine or the launcher.
    part: String,
    pillars: Vec<u32>,
    /// The text of each requirement, by its number.
    asks: BTreeMap<u32, String>,
}

fn spec(text: &str) -> Spec {
    let (head, body) = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
        .expect("a head between ---");
    let value = |key: &str| {
        let mut lines = head.lines();
        lines.find_map(|line| line.strip_prefix(key)).unwrap_or_default().trim().to_string()
    };
    let numbers = value("pillars:").trim_matches(['[', ']']).to_string();
    let numbers = numbers.split(',').filter_map(|number| number.trim().parse().ok());
    let mut asks = BTreeMap::new();
    let (_, body) = body.split_once("## Requirements").expect("requirements");
    for line in body.lines() {
        let Some((number, ask)) = line.split_once(". ") else { continue };
        if let Ok(number) = number.parse::<u32>() {
            let last = asks.keys().next_back().copied().unwrap_or(0);
            assert!(number > last, "{number} comes after {last}");
            asks.insert(number, ask.to_string());
        }
    }
    Spec { state: value("state:"), part: value("part:"), pillars: numbers.collect(), asks }
}

fn specs() -> BTreeMap<String, Spec> {
    let all = files(&root().join("docs/specs"), "md").into_iter();
    let all = all.filter(|path| !path.ends_with("README.md"));
    let named = |path: PathBuf| {
        let name = path.file_name().expect("a name").to_string_lossy().into_owned();
        (name, spec(&fs::read_to_string(path).expect("a text")))
    };
    all.map(named).collect()
}

/// `list.md` or `list.md#7,8`, and where it stands.
struct Anchor {
    place: String,
    spec: String,
    asks: Vec<u32>,
}

fn anchors() -> Vec<Anchor> {
    let mut anchors = Vec::new();
    for (file, text) in sources() {
        for (at, line) in text.lines().enumerate() {
            let Some(rest) = line.trim_start().strip_prefix(ANCHOR) else { continue };
            let place = format!("{file}:{}", at + 1);
            let (spec, asks) = rest.trim().split_once('#').unwrap_or((rest.trim(), ""));
            let numbers = asks.split(',').filter(|number| !number.is_empty()).map(|number| {
                number.parse().unwrap_or_else(|_| panic!("{place}: {number:?} is no number"))
            });
            let asks = numbers.collect();
            anchors.push(Anchor { place, spec: spec.to_string(), asks });
        }
    }
    anchors
}

#[test]
fn each_anchor_leads_to_a_requirement() {
    let specs = specs();
    let mut wrong = Vec::new();
    for Anchor { place, spec, asks } in anchors() {
        let Some(found) = specs.get(&spec) else {
            wrong.push(format!("{place}: there is no {spec}"));
            continue;
        };
        if found.state != "implemented" {
            wrong.push(format!("{place}: {spec} is a {}", found.state));
        }
        let gone = asks.iter().filter(|ask| !found.asks.contains_key(ask));
        wrong.extend(gone.map(|ask| format!("{place}: {spec} has no {ask}")));
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn each_requirement_has_a_test_or_says_why_not() {
    let anchors = anchors();
    let mut wrong = Vec::new();
    let mut open = 0;
    for (name, spec) in specs() {
        if spec.state != "implemented" {
            assert_eq!(spec.state, "draft", "{name}");
            continue;
        }
        let own = anchors.iter().filter(|anchor| anchor.spec == name);
        // So the engine never leaves a part of what it promises to the launcher.
        let start = format!("{}/", spec.part);
        let owns = |anchor: &Anchor| {
            anchor.asks.is_empty() && !is_test(&anchor.place) && anchor.place.starts_with(&start)
        };
        if !own.clone().any(owns) {
            wrong.push(format!("{name}: no code in {start} says that it is about it"));
        }
        let proved = own.flat_map(|anchor| &anchor.asks).copied().collect::<BTreeSet<_>>();
        for (number, ask) in spec.asks {
            let excused = ask.contains("(untested: ");
            open += usize::from(excused);
            match (proved.contains(&number), excused) {
                (false, false) => wrong.push(format!("{name}#{number}: no test, and no reason")),
                (true, true) => wrong.push(format!("{name}#{number}: has a test and an excuse")),
                _ => {}
            }
        }
    }
    println!("{open} requirements have no test");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn each_spec_serves_a_pillar_and_is_in_the_index() {
    let root = root();
    let read = |path: &str| fs::read_to_string(root.join(path)).expect("a text");
    let pillars = read("docs/pillars.md");
    let pillars = pillars.lines().filter_map(|line| line.strip_prefix("## ")?.split_once(". "));
    let pillars = pillars.filter_map(|(number, _)| number.parse().ok()).collect::<BTreeSet<u32>>();
    let (index, plan) = (read("docs/specs/README.md"), read("docs/plan.md"));
    let mut served = BTreeSet::new();
    for (name, spec) in specs() {
        assert!(!spec.pillars.is_empty(), "{name} serves no pillar");
        assert!(spec.pillars.iter().all(|pillar| pillars.contains(pillar)), "{name}");
        let is_there = match spec.state.as_str() {
            "draft" => plan.contains(&format!("](specs/{name})")),
            _ => index.contains(&format!("]({name})")),
        };
        assert!(is_there, "{name} is not in the index, or as a draft not in the plan");
        assert!(!spec.asks.is_empty(), "{name} asks for nothing");
        assert!(["engine", "launcher"].contains(&spec.part.as_str()), "{name} is of no part");
        if spec.state == "implemented" {
            served.extend(spec.pillars);
        }
    }
    assert_eq!(served, pillars, "each pillar has a spec that is there");
}

/// Whether a text has this as a word of its own.
fn says(text: &str, word: &str) -> bool {
    let mut parts = text.split(|sign: char| !sign.is_alphanumeric() && sign != '_');
    parts.any(|part| part == word)
}

/// What the code of the engine must not say: its products, what their plugins are
/// about, and the apps that they talk to.
const WORDS: &[&str] = &[
    "navgator",
    "launcher",
    "git",
    "github",
    "repo",
    "repos",
    "worktree",
    "worktrees",
    "commit",
    "commits",
    "checkout",
    "checkouts",
    "clipboard",
    "agent",
    "agents",
    "atuin",
    "tinycast",
    "raycast",
    "slack",
    "vscode",
    "docker",
    "finder",
];
/// Where one of them is right. A picture of a folder looks where projects keep
/// their logo, and one of the web asks nobody for the avatar of a stranger.
const FINE: &[(&str, &str)] = &[
    ("engine/mac/src/icons/project.rs", "git"),
    ("engine/mac/src/icons/project.rs", "github"),
    ("engine/mac/src/icons/project.rs", "checkouts"),
    ("engine/mac/src/icons/fetch.rs", "github"),
    ("engine/mac/src/board.rs", "clipboard"),
    // A path is short from the top of its project on.
    ("engine/mac/src/paths.rs", "git"),
];

// spec: docs/specs/engine.md#2
#[test]
fn the_engine_names_no_product() {
    let mut wrong = Vec::new();
    for (place, text) in sources() {
        if !place.starts_with("engine/") || !place.contains("/src/") || is_test(&place) {
            continue;
        }
        let text = code(&text).to_lowercase();
        let text = ["core", "mac", "panel"]
            .iter()
            .fold(text, |text, name| text.replace(&format!("navgator_{name}"), "engine"));
        for word in WORDS {
            match (says(&text, word), FINE.contains(&(place.as_str(), word))) {
                (true, false) => wrong.push(format!("{place} says {word}")),
                (false, true) => wrong.push(format!("{place} does not say {word} any more")),
                _ => {}
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// spec: docs/specs/engine.md#1
#[test]
fn the_engine_needs_nothing_of_what_is_built_with_it() {
    let mut wrong = Vec::new();
    for path in files(&root().join("engine"), "toml") {
        let text = fs::read_to_string(&path).expect("a text");
        // Also not for its tests.
        let outside = text.lines().filter(|line| line.contains("path = \"../"));
        let outside = outside.filter(|line| {
            !["../core", "../mac", "../panel"]
                .iter()
                .any(|own| line.contains(&format!("\"{own}\"")))
        });
        wrong.extend(outside.map(|line| format!("{}: {line}", path.display())));
    }
    for (place, text) in sources() {
        let crates = ["navgator_product", "navgator_plugins", "navgator_demo"];
        if place.starts_with("engine/") && !place.ends_with("tests/specs.rs") {
            let used = crates.iter().filter(|name| text.contains(*name));
            wrong.extend(used.map(|name| format!("{place} uses {name}")));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The modules of `launcher/plugins` that bring a plugin.
const PLUGINS: &[&str] = &[
    "apps",
    "atuin",
    "clipboard",
    "dev",
    "files",
    "finder",
    "folders",
    "git",
    "github",
    "keyboard",
    "keys",
    "launcher",
    "menus",
    "pointer",
    "screenshots",
    "tools",
    "web",
    "windows",
];
/// What some of them share. `git` reads repos for all who need to know one, and
/// the others are plain helpers that live there.
const SHARED: &[&str] = &["git", "files::text", "tools::", "web::address"];

// spec: docs/specs/plugins.md#1,4
#[test]
fn a_plugin_knows_no_other_one() {
    let mut wrong = Vec::new();
    for (place, text) in sources() {
        let Some(own) = place.strip_prefix("launcher/plugins/src/") else { continue };
        let own = own.split(['/', '.']).next().unwrap_or_default();
        if !PLUGINS.contains(&own) || is_test(&place) {
            continue;
        }
        let text = code(&text).split_whitespace().collect::<String>();
        // It has a `Base`, as one from a folder will.
        if ["host::Host", "host::{"].iter().any(|host| text.contains(host)) {
            wrong.push(format!("{place} uses the host"));
        }
        for used in uses(&text) {
            let other = used.split("::").next().unwrap_or_default();
            let shared = SHARED.iter().any(|shared| used.starts_with(shared));
            if PLUGINS.contains(&other) && other != own && !shared {
                wrong.push(format!("{place} uses {used}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What a text without spaces takes from its own crate: `run`, `files::paths`.
fn uses(text: &str) -> Vec<String> {
    let mut used = Vec::new();
    for part in text.split("crate::").skip(1) {
        let Some(group) = part.strip_prefix('{') else {
            used.push(
                part.split([';', ',', '(', ')', '<', '{', '&', '.'])
                    .next()
                    .unwrap_or("")
                    .to_string(),
            );
            continue;
        };
        let (mut depth, mut one) = (0, String::new());
        for sign in group.chars() {
            match sign {
                '}' if depth == 0 => break,
                ',' if depth == 0 => used.push(std::mem::take(&mut one)),
                _ => {
                    depth += i32::from(sign == '{') - i32::from(sign == '}');
                    one.push(sign);
                }
            }
        }
        used.push(one);
    }
    used
}

// spec: docs/specs/plugins.md#3
#[test]
fn the_panel_knows_no_plugin() {
    let mut wrong = Vec::new();
    for (place, text) in sources() {
        if !place.starts_with("engine/panel/src/") || is_test(&place) {
            continue;
        }
        let text = code(&text);
        for plugin in PLUGINS {
            if text.contains(&format!("\"{plugin}:")) {
                wrong.push(format!("{place} names {plugin}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_group_of_uses_comes_apart() {
    let text = "usecrate::{access::{self,Value},run,tools::{item,list}};crate::git::PLUGIN;";
    assert_eq!(uses(text), ["access::{self,Value}", "run", "tools::{item,list}", "git::PLUGIN"]);
}

/// A file that moves leaves no text behind that still names its old place.
#[test]
fn each_link_of_a_text_leads_to_a_file() {
    let root = root();
    let mut texts = Vec::from_iter([root.join("README.md"), root.join("AGENTS.md")]);
    texts.extend(
        ["docs", "plugins", "skills"].iter().flat_map(|name| files(&root.join(name), "md")),
    );
    for text in texts {
        let folder = text.parent().expect("a folder");
        let read = fs::read_to_string(&text).expect("a text");
        for link in read.split("](").skip(1).filter_map(|rest| rest.split(')').next()) {
            let file = link.split('#').next().unwrap_or_default();
            let there = file.is_empty() || file.contains(':') || folder.join(file).exists();
            assert!(there, "{} links to {link}", text.display());
        }
    }
}
