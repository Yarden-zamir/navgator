//! What a project can run, from the files that say so. No program starts for
//! it, because someone reads them for each selection.

use crate::paths;
use serde_json::Value;
use std::{collections::BTreeSet, path::Path};

/// Enough for any project that a person still overlooks.
const MOST: usize = 60;
/// A larger file is generated.
const LARGEST: u64 = 2_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Script {
    /// The words that a person would type.
    pub label: String,
    pub program: String,
    pub args: Vec<String>,
    /// The part that tells what it is for, such as `dev`.
    name: String,
}

impl Script {
    fn new(words: &[&str], name: &str) -> Self {
        Self {
            label: words.join(" "),
            program: words[0].to_string(),
            args: words[1..].iter().map(ToString::to_string).collect(),
            name: name.to_string(),
        }
    }

    pub fn id(&self) -> String {
        format!("run:{}", self.label)
    }

    /// What people start most comes first.
    fn weight(&self) -> usize {
        const USUAL: &[&str] = &[
            "dev", "start", "serve", "run", "up", "watch", "test", "build", "check", "lint",
            "format", "fmt",
        ];
        USUAL.iter().position(|name| *name == self.name).unwrap_or(USUAL.len())
    }
}

pub(super) fn find(folder: &Path) -> Vec<Script> {
    let read = |name: &str| {
        let bytes = paths::read(&folder.join(name), LARGEST).ok()?;
        String::from_utf8(bytes).ok()
    };
    let has = |name: &str| folder.join(name).exists();
    // A file with a mistake has no scripts. Its own tool explains the mistake.
    let json = |name: &str| serde_json::from_str::<Value>(&read(name)?).ok();
    let toml = |name: &str| toml::from_str::<Value>(&read(name)?).ok();
    let mut scripts = Vec::new();

    if let Some(t3) = json("t3.json") {
        let list = t3["scripts"].as_array().into_iter().flatten();
        scripts.extend(list.filter_map(|script| {
            let (name, command) = (script["name"].as_str()?, script["command"].as_str()?);
            let label = name.to_string();
            Some(Script { label, ..Script::new(&["/bin/sh", "-c", command], "dev") })
        }));
    }
    if let Some(package) = json("package.json") {
        let mut names = keys(&package["scripts"]);
        let all = names.clone();
        // npm runs these around another script by itself.
        names.retain(|name| {
            let around = ["pre", "post"].iter().filter_map(|start| name.strip_prefix(start));
            !around.into_iter().any(|rest| rest == "pare" || all.iter().any(|name| name == rest))
        });
        let runner = runner(&package, has);
        let words = if matches!(runner, "npm" | "bun") { &[runner, "run"][..] } else { &[runner] };
        scripts.extend(each(words, &names));
    }
    for deno in ["deno.json", "deno.jsonc"].iter().filter_map(|name| json(name)) {
        scripts.extend(each(&["deno", "task"], &keys(&deno["tasks"])));
    }
    if let Some(cargo) = toml("Cargo.toml") {
        if has("src/main.rs") || cargo.get("bin").is_some() {
            scripts.push(Script::new(&["cargo", "run"], "run"));
        }
        scripts.push(Script::new(&["cargo", "test"], "test"));
        scripts.push(Script::new(&["cargo", "build", "--release"], "build"));
    }
    if has("go.mod") {
        if has("main.go") {
            scripts.push(Script::new(&["go", "run", "."], "run"));
        }
        scripts.push(Script::new(&["go", "test", "./..."], "test"));
    }
    if let Some(python) = toml("pyproject.toml").filter(|_| has("uv.lock")) {
        scripts.extend(each(&["uv", "run"], &keys(&python["project"]["scripts"])));
    }
    // The disk may not tell the first two apart, so one file is enough.
    if let Some(text) = ["justfile", "Justfile", ".justfile"].iter().find_map(|name| read(name)) {
        scripts.extend(each(&["just"], &recipes(&text)));
    }
    if let Some(text) = ["GNUmakefile", "makefile", "Makefile"].iter().find_map(|name| read(name)) {
        scripts.extend(each(&["make"], &targets(&text)));
    }
    for mise in ["mise.toml", ".mise.toml"].iter().filter_map(|name| toml(name)) {
        scripts.extend(each(&["mise", "run"], &keys(&mise["tasks"])));
    }
    let compose = ["compose.yaml", "compose.yml", "docker-compose.yml", "docker-compose.yaml"];
    if compose.iter().any(|name| has(name)) {
        scripts.push(Script::new(&["docker", "compose", "up"], "up"));
    }
    // The sort is stable: the rest stays in the order of the files.
    scripts.sort_by_key(Script::weight);
    scripts.truncate(MOST);
    scripts
}

/// The same command for each name.
fn each<'a>(before: &'a [&str], names: &'a [String]) -> impl Iterator<Item = Script> + 'a {
    names.iter().map(move |name| Script::new(&[before, &[name]].concat(), name))
}

/// The package manager that this project uses.
fn runner(package: &Value, has: impl Fn(&str) -> bool) -> &'static str {
    let named = package["packageManager"].as_str().unwrap_or_default();
    let named = named.split('@').next().unwrap_or_default();
    let locks = [
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lock", "bun"),
        ("bun.lockb", "bun"),
    ];
    let by_name = ["pnpm", "yarn", "bun", "npm"].into_iter().find(|name| *name == named);
    let by_lock = || locks.iter().find(|(file, _)| has(file)).map(|(_, name)| *name);
    by_name.or_else(by_lock).unwrap_or("npm")
}

/// By name: the order in the file depends on how serde_json was built.
fn keys(table: &Value) -> Vec<String> {
    let names = table.as_object().into_iter().flat_map(|table| table.keys().cloned());
    names.collect::<BTreeSet<_>>().into_iter().collect()
}

fn is_name(name: &str) -> bool {
    name.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && name.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':'))
}

/// The recipes of a justfile that run without an argument.
fn recipes(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut private = false;
    for line in text.lines() {
        if line.starts_with('[') {
            private |= line.contains("private");
            continue;
        }
        let Some((head, tail)) = line.split_once(':') else {
            private &= line.starts_with('#');
            continue;
        };
        // `name := value` sets a variable.
        if line.starts_with([' ', '\t', '#']) || tail.starts_with('=') {
            continue;
        }
        let mut words = head.split_whitespace();
        let name = words.next().unwrap_or_default().trim_start_matches('@');
        let needs = words.any(|word| !word.contains('=') && !word.starts_with('*'));
        if !private && !needs && is_name(name) {
            found.push(name.to_string());
        }
        private = false;
    }
    found
}

/// The targets of a makefile that are commands. When it names them with
/// `.PHONY`, the others are files.
fn targets(text: &str) -> Vec<String> {
    let text = text.replace("\\\n", " ");
    let mut found = Vec::<String>::new();
    let mut phony = Vec::<String>::new();
    for line in text.lines() {
        if line.starts_with(['\t', ' ', '#']) {
            continue;
        }
        let Some((head, tail)) = line.split_once(':') else {
            continue;
        };
        if tail.trim_start_matches(':').starts_with('=') || head.contains('=') {
            continue;
        }
        if head.trim() == ".PHONY" {
            let names = tail.split('#').next().unwrap_or_default();
            phony.extend(names.split_whitespace().map(str::to_string));
            continue;
        }
        for name in head.split_whitespace().filter(|name| is_name(name)) {
            if !found.iter().any(|have| have == name) {
                found.push(name.to_string());
            }
        }
    }
    if phony.is_empty() {
        found.retain(|name| !name.contains('.'));
    } else {
        found.retain(|name| phony.contains(name));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_project_offers_what_its_files_can_run() {
        let package = r#"{"scripts": {"zip": "x", "prebuild": "x", "build": "x",
            "prepare": "x", "preview": "x", "dev": "x"}}"#;
        let t3 = r#"{"scripts": [{"name": "Preview", "command": "a && b"}]}"#;
        let just = "set shell := [\"sh\"]\nname := \"x\"\n# note: this\n@zip target='x':\n  a: b\n\
                    deploy where:\n  x\n[private]\nhidden:\n  x\n_helper:\n  x\ntest *args: build\n  x\n";
        let make = "CC := gcc\nX = a:b\n.PHONY: all \\\n  clean\nall: out.o\n\tcc a:b\n\
                    out.o: a.c\n\tcc\nclean:\n\trm x\n%.o: %.c\n";
        for (files, scripts) in [
            (
                vec![("package.json", package), ("pnpm-lock.yaml", "")],
                "pnpm dev, pnpm build, pnpm preview, pnpm zip",
            ),
            (
                vec![(
                    "package.json",
                    r#"{"packageManager": "yarn@4.1.0", "scripts": {"dev": "x"}}"#,
                )],
                "yarn dev",
            ),
            (vec![("package.json", r#"{"scripts": {"dev": "x"}}"#)], "npm run dev"),
            (vec![("package.json", "{ broken")], ""),
            (vec![("deno.json", r#"{"tasks": {"dev": "x"}}"#)], "deno task dev"),
            (vec![("go.mod", ""), ("main.go", "")], "go run ., go test ./..."),
            (
                vec![("pyproject.toml", "[project.scripts]\ntide = \"x\"\n"), ("uv.lock", "")],
                "uv run tide",
            ),
            (
                vec![
                    ("Cargo.toml", "[package]\nname = \"x\"\n"),
                    ("src/main.rs", ""),
                    ("compose.yaml", ""),
                    ("mise.toml", "[tasks.deploy]\nrun = \"x\"\n"),
                    ("t3.json", t3),
                ],
                "Preview, cargo run, docker compose up, cargo test, cargo build --release, \
                 mise run deploy",
            ),
            // Only what runs without an argument, and what is no file.
            (vec![("justfile", just)], "just test, just zip"),
            (vec![("Makefile", make)], "make all, make clean"),
            (vec![("Makefile", "a.o: a.c\ntest:\n\tx\n")], "make test"),
        ] {
            let folder = tempfile::tempdir().expect("a folder");
            for (name, text) in files {
                let path = folder.path().join(name);
                fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
                fs::write(path, text).expect("writable");
            }
            let found = find(folder.path());
            let labels = found.iter().map(|script| &*script.label).collect::<Vec<_>>();
            assert_eq!(labels.join(", "), scripts);
        }
    }
}
