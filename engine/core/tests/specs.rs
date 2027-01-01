//! Binds the specs to the code (docs/specs/README.md), and checks the rules of
//! the code that no other test can see.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the repo")
}

/// Each file with this end below these folders, by its place in the repo.
fn texts(folders: &[&str], end: &str) -> BTreeMap<String, String> {
    let (root, mut found) = (root(), BTreeMap::new());
    let mut open = folders.iter().map(|folder| root.join(folder)).collect::<Vec<_>>();
    while let Some(path) = open.pop() {
        if path.is_dir() && !path.ends_with("target") {
            let inside = fs::read_dir(path).expect("a folder");
            open.extend(inside.map(|entry| entry.expect("readable").path()));
        } else if path.extension().is_some_and(|have| have == end) {
            let place = path.strip_prefix(&root).expect("in the repo").to_string_lossy();
            found.insert(place.into_owned(), fs::read_to_string(&path).expect("a text"));
        }
    }
    found
}

fn is_test(place: &str) -> bool {
    place.contains("/tests/") || place.ends_with("tests.rs")
}

/// What runs for the user: without the tests, and without words about it.
fn code(folder: &str) -> impl Iterator<Item = (String, String)> {
    let all = texts(&[folder], "rs").into_iter().filter(|(place, _)| !is_test(place));
    all.map(|(place, text)| {
        let code = text.split("#[cfg(test)]\nmod tests").next().unwrap_or_default().lines();
        let code = code.filter(|line| !line.trim_start().starts_with("//"));
        (place, code.collect::<Vec<_>>().join("\n"))
    })
}

/// The values of the head of a spec, and its requirements by their numbers.
fn spec(text: &str) -> (BTreeMap<&str, &str>, BTreeMap<u32, &str>) {
    let head = text.split("---\n").nth(1).expect("a head between ---");
    let (_, body) = text.split_once("## Requirements").expect("requirements");
    let asks = body.lines().filter_map(|line| line.split_once(". "));
    let asks = asks.filter_map(|(number, ask)| Some((number.parse::<u32>().ok()?, ask)));
    let asks = asks.collect::<Vec<_>>();
    assert!(asks.is_sorted_by(|one, next| one.0 < next.0), "a new one comes last: {asks:?}");
    (head.lines().filter_map(|line| line.split_once(": ")).collect(), asks.into_iter().collect())
}

#[test]
fn each_requirement_has_a_test_and_each_spec_its_code() {
    let (all, docs) = (texts(&["docs/specs"], "md"), texts(&["docs"], "md"));
    let specs = all.iter().filter(|(place, _)| !place.ends_with("README.md"));
    let specs = specs.map(|(place, text)| (place.as_str(), spec(text))).collect::<BTreeMap<_, _>>();
    let mut wrong = Vec::new();
    let (mut proved, mut owned) = (BTreeSet::new(), BTreeSet::new());
    for (file, text) in texts(&["engine", "launcher", "demo"], "rs") {
        for line in text.lines().filter_map(|line| line.trim_start().strip_prefix("// spec: ")) {
            let (place, asks) = line.trim().split_once('#').unwrap_or((line.trim(), ""));
            let Some((place, (head, known))) = specs.get_key_value(place) else {
                wrong.push(format!("{file}: there is no {place}"));
                continue;
            };
            if head["state"] != "implemented" {
                wrong.push(format!("{file}: {place} is no spec of code"));
            }
            for ask in asks.split(',').filter(|ask| !ask.is_empty()) {
                match ask.parse().ok().filter(|ask| known.contains_key(ask)) {
                    Some(ask) => drop(proved.insert((*place, ask))),
                    None => wrong.push(format!("{file}: {place} has no {ask}")),
                }
            }
            // So the engine never leaves a part of what it promises to the launcher.
            if asks.is_empty() && !is_test(&file) && file.starts_with(&format!("{}/", head["part"]))
            {
                owned.insert(*place);
            }
        }
    }
    let pillars = docs["docs/pillars.md"].lines().filter_map(|line| line.strip_prefix("## "));
    let pillars = pillars.filter_map(|line| line.split_once(". ")?.0.parse::<u32>().ok());
    let pillars = pillars.collect::<BTreeSet<_>>();
    let mut served = BTreeSet::new();
    for (place, (head, asks)) in &specs {
        let (is_there, name) = (head["state"] == "implemented", place.rsplit('/').next());
        let name = name.unwrap_or_default();
        let serves = head["pillars"].trim_matches(['[', ']']).split(", ");
        let serves =
            serves.map(|number| number.parse().expect("a pillar")).collect::<BTreeSet<_>>();
        let listed = match head["state"] {
            "draft" => docs["docs/plan.md"].contains(&format!("](specs/{name})")),
            _ => docs["docs/specs/README.md"].contains(&format!("]({name})")),
        };
        if !listed
            || asks.is_empty()
            || !serves.is_subset(&pillars)
            || is_there && !owned.contains(place)
        {
            wrong.push(format!("{place}: not in the index, without requirements, pillar or code"));
        }
        for (number, ask) in asks.iter().filter(|_| is_there) {
            if proved.contains(&(*place, *number)) == ask.contains("(untested: ") {
                wrong.push(format!("{place}#{number}: a test, or else a reason why not"));
            }
        }
        served.extend(serves.into_iter().filter(|_| is_there));
    }
    assert_eq!(served, pillars, "each pillar has a spec that is there");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What the code of the engine must not say: its products, what their plugins are
/// about, and the apps that they talk to.
const WORDS: &str = "navgator launcher git github repo repos worktree worktrees commit commits \
    checkout checkouts clipboard agent agents atuin tinycast raycast slack vscode docker finder";
/// Where one of them is right. A picture of a folder looks where projects keep
/// their logo, one of the web asks nobody for the avatar of a stranger, and a
/// path is short from the top of its project on.
const FINE: &str = "icons/project.rs:git icons/project.rs:github icons/project.rs:checkouts \
    icons/fetch.rs:github board.rs:clipboard paths.rs:git";
/// The modules of `launcher/plugins` that bring a plugin.
const PLUGINS: &str = "apps atuin clipboard dev files finder folders git github keyboard keys \
    launcher menus pointer screenshots tools web windows";
/// What some of them share. `git` reads repos for all who need to know one, and
/// the others are plain helpers that live there.
const SHARED: [&str; 4] = ["git", "files::text", "tools::", "web::address"];

// spec: docs/specs/engine.md#1,2
// spec: docs/specs/plugins.md#3
#[test]
fn the_engine_knows_nothing_of_what_is_built_with_it() {
    let mut said = BTreeSet::new();
    for (place, text) in code("engine").filter(|(place, _)| place.contains("/src/")) {
        for plugin in PLUGINS.split_whitespace() {
            assert!(!text.contains(&format!("\"{plugin}:")), "{place} names {plugin}");
        }
        let text = ["navgator_core", "navgator_mac", "navgator_panel"]
            .iter()
            .fold(text.to_lowercase(), |text, name| text.replace(name, "engine"));
        let words = text.split(|sign: char| !sign.is_alphanumeric() && sign != '_');
        let words = words.collect::<BTreeSet<_>>();
        let bad = WORDS.split_whitespace().filter(|word| words.contains(word));
        said.extend(
            bad.map(|word| format!("{}:{word}", place.trim_start_matches("engine/mac/src/"))),
        );
    }
    assert_eq!(said, FINE.split_whitespace().map(str::to_string).collect());
    // Also not for its tests. Without this, no code of it can use them.
    for (place, text) in texts(&["engine"], "toml") {
        let mut needs = text.split("path = \"").skip(1).filter(|path| path.starts_with(".."));
        let own = ["../core\"", "../mac\"", "../panel\""];
        assert!(needs.all(|path| own.iter().any(|own| path.starts_with(own))), "{place}");
    }
}

// spec: docs/specs/plugins.md#1,4
#[test]
fn a_plugin_knows_no_other_one() {
    for (place, text) in code("launcher/plugins/src") {
        let own = place.trim_start_matches("launcher/plugins/src/").split(['/', '.']).next();
        let own = own.unwrap_or_default();
        let is_plugin = |name: &str| PLUGINS.split_whitespace().any(|plugin| plugin == name);
        if !is_plugin(own) {
            continue;
        }
        let text = text.split_whitespace().collect::<String>();
        // It has a `Base`, as one from a folder will.
        assert!(!text.contains("host::Host") && !text.contains("host::{"), "{place} uses the host");
        for part in text.split("crate::").skip(1) {
            // One name, or a group up to its end.
            let group = part.strip_prefix('{').and_then(|group| group.split("};").next());
            for used in group.unwrap_or(part).split(['{', ',']).take(if group.is_some() {
                usize::MAX
            } else {
                1
            }) {
                let other = used.split(|sign: char| !sign.is_alphanumeric() && sign != '_').next();
                let other = other.unwrap_or_default();
                let fine = other == own || SHARED.iter().any(|shared| used.starts_with(shared));
                assert!(fine || !is_plugin(other), "{place} uses {used}");
            }
        }
    }
}

/// A file that moves leaves no text behind that still names its old place.
#[test]
fn each_link_of_a_text_leads_to_a_file() {
    for (place, text) in texts(&["README.md", "AGENTS.md", "docs", "plugins", "skills"], "md") {
        let folder = root().join(&place).parent().expect("a folder").to_path_buf();
        for link in text.split("](").skip(1).filter_map(|rest| rest.split(')').next()) {
            let file = link.split('#').next().unwrap_or_default();
            let there = file.is_empty() || file.contains(':') || folder.join(file).exists();
            assert!(there, "{place} links to {link}");
        }
    }
}
