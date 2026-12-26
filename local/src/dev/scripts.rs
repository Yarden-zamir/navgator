//! What a project can run, from the files that say so. No program starts for
//! it, because this runs for each selection.

use serde_json::Value;
use std::{fs, path::Path};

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
            args: words[1..].iter().map(|word| (*word).to_string()).collect(),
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
        USUAL
            .iter()
            .position(|name| *name == self.name)
            .unwrap_or(USUAL.len())
    }
}

pub(super) fn find(folder: &Path) -> Vec<Script> {
    let read = |name: &str| {
        let path = folder.join(name);
        fs::metadata(&path)
            .ok()
            .filter(|about| about.is_file() && about.len() < LARGEST)?;
        fs::read_to_string(path).ok()
    };
    let has = |name: &str| folder.join(name).exists();
    let mut scripts = Vec::new();
    // A file with a mistake has no scripts. Its own tool explains the mistake.
    let json = |name: &str| serde_json::from_str::<Value>(&read(name)?).ok();
    let toml = |name: &str| read(name)?.parse::<toml::Table>().ok();

    if let Some(t3) = json("t3.json") {
        let list = t3["scripts"].as_array().into_iter().flatten();
        scripts.extend(list.filter_map(|script| {
            let (name, command) = (script["name"].as_str()?, script["command"].as_str()?);
            Some(Script {
                label: name.to_string(),
                program: "/bin/sh".to_string(),
                args: vec!["-c".to_string(), command.to_string()],
                name: "dev".to_string(),
            })
        }));
    }
    if let Some(package) = json("package.json") {
        let runner = runner(&package, has);
        let names = keys(package["scripts"].as_object());
        for name in &names {
            // npm runs these around another script by itself.
            let around = ["pre", "post"].iter().any(|start| {
                name.strip_prefix(start)
                    .is_some_and(|rest| rest == "pare" || names.iter().any(|name| name == rest))
            });
            if !around {
                scripts.push(match runner {
                    "npm" | "bun" => Script::new(&[runner, "run", name], name),
                    _ => Script::new(&[runner, name], name),
                });
            }
        }
    }
    for file in ["deno.json", "deno.jsonc"] {
        if let Some(deno) = json(file) {
            let names = keys(deno["tasks"].as_object());
            scripts.extend(
                names
                    .iter()
                    .map(|name| Script::new(&["deno", "task", name], name)),
            );
        }
    }
    if let Some(cargo) = toml("Cargo.toml") {
        if has("src/main.rs") || cargo.contains_key("bin") {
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
        let list = python
            .get("project")
            .and_then(|project| project.get("scripts"));
        for name in list
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::Table::keys)
        {
            scripts.push(Script::new(&["uv", "run", name], name));
        }
    }
    for file in ["justfile", "Justfile", ".justfile"] {
        if let Some(text) = read(file) {
            let names = recipes(&text);
            scripts.extend(names.iter().map(|name| Script::new(&["just", name], name)));
            // The disk may not tell the first two apart.
            break;
        }
    }
    if let Some(text) = ["GNUmakefile", "makefile", "Makefile"]
        .iter()
        .find_map(|name| read(name))
    {
        let names = targets(&text);
        scripts.extend(names.iter().map(|name| Script::new(&["make", name], name)));
    }
    for file in ["mise.toml", ".mise.toml"] {
        let tasks = toml(file).and_then(|mut mise| mise.remove("tasks"));
        for name in tasks
            .iter()
            .filter_map(toml::Value::as_table)
            .flat_map(toml::Table::keys)
        {
            scripts.push(Script::new(&["mise", "run", name], name));
        }
    }
    let compose = [
        "compose.yaml",
        "compose.yml",
        "docker-compose.yml",
        "docker-compose.yaml",
    ];
    if compose.iter().any(|name| has(name)) {
        scripts.push(Script::new(&["docker", "compose", "up"], "up"));
    }
    // The sort is stable: the rest stays in the order of the files.
    scripts.sort_by_key(Script::weight);
    scripts.truncate(MOST);
    scripts
}

/// The package manager that this project uses.
fn runner(package: &Value, has: impl Fn(&str) -> bool) -> &'static str {
    let named = package["packageManager"].as_str().unwrap_or_default();
    let named = named.split('@').next().unwrap_or_default();
    let known = ["pnpm", "yarn", "bun", "npm"];
    if let Some(name) = known.iter().find(|name| **name == named) {
        return name;
    }
    [
        ("pnpm-lock.yaml", "pnpm"),
        ("yarn.lock", "yarn"),
        ("bun.lock", "bun"),
        ("bun.lockb", "bun"),
    ]
    .iter()
    .find(|(file, _)| has(file))
    .map_or("npm", |(_, name)| name)
}

/// By name: the order in the file depends on how serde_json was built.
fn keys(object: Option<&serde_json::Map<String, Value>>) -> Vec<String> {
    let names = object.into_iter().flat_map(serde_json::Map::keys);
    let mut names = names.cloned().collect::<Vec<_>>();
    names.sort();
    names
}

fn is_name(name: &str) -> bool {
    name.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':'))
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

    fn labels(files: &[(&str, &str)]) -> Vec<String> {
        let folder = tempfile::tempdir().expect("a folder");
        for (name, text) in files {
            let path = folder.path().join(name);
            fs::create_dir_all(path.parent().expect("a parent")).expect("a folder");
            fs::write(path, text).expect("writable");
        }
        let scripts = find(folder.path()).into_iter();
        scripts.map(|script| script.label).collect()
    }

    #[test]
    fn scripts_use_the_package_manager_of_the_project() {
        let package = r#"{"scripts": {"zip": "x", "prebuild": "x", "build": "x",
            "prepare": "x", "preview": "x", "dev": "x"}}"#;
        assert_eq!(
            labels(&[("package.json", package), ("pnpm-lock.yaml", "")]),
            ["pnpm dev", "pnpm build", "pnpm preview", "pnpm zip"]
        );
        let named = r#"{"packageManager": "yarn@4.1.0", "scripts": {"dev": "x"}}"#;
        assert_eq!(labels(&[("package.json", named)]), ["yarn dev"]);
        let plain = r#"{"scripts": {"dev": "x"}}"#;
        assert_eq!(labels(&[("package.json", plain)]), ["npm run dev"]);
        assert!(labels(&[("package.json", "{ broken")]).is_empty());
    }

    #[test]
    fn a_makefile_shows_commands_and_no_files() {
        let text = "CC := gcc\nX = a:b\n.PHONY: all \\\n  clean\nall: out.o\n\tcc a:b\n\
                    out.o: a.c\n\tcc\nclean:\n\trm x\n%.o: %.c\n";
        assert_eq!(targets(text), ["all", "clean"]);
        assert_eq!(targets("a.o: a.c\ntest:\n\tx\n"), ["test"]);
    }

    #[test]
    fn a_justfile_shows_what_runs_without_an_argument() {
        let text = "set shell := [\"sh\"]\nname := \"x\"\n# note: this\n@build target='x':\n  a: b\n\
                    deploy where:\n  x\n[private]\nhidden:\n  x\n_helper:\n  x\ntest *args: build\n  x\n";
        assert_eq!(recipes(text), ["build", "test"]);
    }

    #[test]
    fn other_tools_count_too() {
        assert_eq!(
            labels(&[
                ("Cargo.toml", "[package]\nname = \"x\"\n"),
                ("src/main.rs", ""),
                ("compose.yaml", ""),
                ("mise.toml", "[tasks.deploy]\nrun = \"x\"\n"),
                (
                    "t3.json",
                    r#"{"scripts": [{"name": "Preview", "command": "a && b"}]}"#
                ),
            ]),
            [
                "Preview",
                "cargo run",
                "docker compose up",
                "cargo test",
                "cargo build --release",
                "mise run deploy"
            ]
        );
    }
}
