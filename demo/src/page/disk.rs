//! The folder `~/code`, in memory: what is in it, and what its files show.

use super::{data::Data, dice, tab};
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Node, Row, Tone},
    item::{kind, Item, ItemId},
    plugin::{Batch, Info, Plugin, Scan, Sink, Tab},
    problem::Problem,
};
use serde_json::json;
use std::sync::{Arc, Mutex, MutexGuard};

pub struct Disk {
    state: Mutex<State>,
}

struct State {
    items: Vec<Item>,
    gone: Vec<ItemId>,
}

impl Disk {
    pub fn new(data: &Data) -> Self {
        Self {
            state: Mutex::new(State {
                items: data.here.clone(),
                gone: Vec::new(),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("no job panics with the lock")
    }

    pub fn has(&self, path: &str) -> bool {
        self.state()
            .items
            .iter()
            .any(|item| item.id == ItemId::path(path))
    }

    pub fn inside(&self, id: &ItemId) -> Vec<Item> {
        let state = self.state();
        let inside = state
            .items
            .iter()
            .filter(|item| item.parent.as_ref() == Some(id));
        inside.cloned().collect()
    }

    /// Add a thing, or put it in the place of the one with its id.
    pub fn put(&self, item: Item) {
        let mut state = self.state();
        state.gone.retain(|id| *id != item.id);
        state.items.retain(|old| old.id != item.id);
        state.items.push(item);
    }

    pub fn remove(&self, id: &ItemId) {
        let mut state = self.state();
        state.items.retain(|item| item.id != *id);
        state.gone.push(id.clone());
    }
}

pub struct Folders(pub Arc<Disk>);

impl Plugin for Folders {
    fn info(&self) -> Info {
        Info {
            id: "folders".to_string(),
            paths: true,
            name: "Folders".to_string(),
            about: "Folders, repos and worktrees on this Mac".to_string(),
            icon: super::glyph("\u{f07c}"),
            source: Some(json!({
                "type": "object",
                "required": ["path"],
                "properties": {
                    "path": { "type": "string", "title": "Folder", "description": "Such as ~/code" },
                    "depth": { "type": "integer", "title": "Depth", "description": "How deep to look for repos" },
                },
            })),
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_some() {
            return sink.done(Ok(()));
        }
        let path = scan.options["path"].as_str().unwrap_or_default();
        if path.trim_end_matches('/') != "~/code" {
            return sink.done(Err(Problem::new(format!("Cannot look into {path}"))
                .because("This demo has only one folder, ~/code.")));
        }
        let state = self.0.state();
        let (items, gone) = (state.items.clone(), state.gone.clone());
        drop(state);
        sink.put(Batch::Put(items));
        sink.put(Batch::Gone(gone));
        sink.put(Batch::Complete);
        sink.done(Ok(()));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        match item.kind.as_str() {
            kind::GROUP if item.path.is_some() => {
                vec![tab("summary", "Overview", "\u{f0ca}", 50)]
            }
            _ => Vec::new(),
        }
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        let inside = self.0.inside(&item.id);
        let open = inside.iter().map(|repo| self.0.inside(&repo.id).len());
        let count = |icon: &str, count: usize, word: &str| Fact {
            icon: super::glyph(icon),
            text: format!("{count} {word}"),
        };
        let facts = vec![
            count("\u{f401}", inside.len(), "repos"),
            count("\u{e725}", open.sum(), "worktrees"),
        ];
        let rows = inside.iter().map(|repo| Row {
            icon: super::glyph("\u{f401}"),
            text: repo.name.clone(),
            about: repo.about.clone(),
            tone: Tone::Plain,
            to: Some(Link::Item(repo.id.clone())),
        });
        sink.put(Doc::of([
            Block::Facts { facts },
            Block::Rows {
                title: Some("Repos".to_string()),
                rows: rows.collect(),
            },
        ]));
        sink.done(Ok(()));
    }
}

/// README and files.
pub struct Files(pub Arc<Data>);

impl Plugin for Files {
    fn info(&self) -> Info {
        Info {
            id: "files".to_string(),
            name: "Files".to_string(),
            about: "README, files and folders".to_string(),
            icon: super::glyph("\u{f016}"),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        if item.path.is_none() {
            return Vec::new();
        }
        let files = tab("files", "Files", "\u{f07c}", 20);
        match item.kind.as_str() {
            kind::REPO => vec![tab("readme", "README", "\u{f02d}", 50), files],
            kind::WORKTREE => vec![tab("readme", "README", "\u{f02d}", 30), files],
            kind::FOLDER => vec![files],
            _ => Vec::new(),
        }
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        sink.put(Doc::of([if tab == "readme" {
            Block::Markdown {
                text: self.0.story(item).readme,
                base: None,
                pictures: None,
            }
        } else {
            Block::Tree {
                nodes: files(item, &self.0),
            }
        }]));
        sink.done(Ok(()));
    }
}

fn node(name: &str, children: Vec<Node>) -> Node {
    Node {
        name: name.to_string(),
        path: None,
        folder: !children.is_empty(),
        children,
    }
}

/// The files that a project in this language usually has.
fn files(item: &Item, data: &Data) -> Vec<Node> {
    let leaf = |names: &[&str]| {
        names
            .iter()
            .map(|name| node(name, Vec::new()))
            .collect::<Vec<_>>()
    };
    if item.kind == kind::FOLDER {
        return leaf(&[
            "boarding-pass.pdf",
            "map-of-the-harbour.png",
            "invoice-0042.pdf",
        ]);
    }
    let name = super::data::full_name(item);
    let repo = data
        .here
        .iter()
        .find(|one| one.kind == kind::REPO && super::data::full_name(one) == name);
    let lang = repo
        .and_then(|repo| repo.facts.get("lang"))
        .map_or("", String::as_str);
    let (top, source): (&[&str], &[&str]) = match lang {
        "Rust" => (
            &["Cargo.lock", "Cargo.toml"],
            &["main.rs", "gauge.rs", "chart.rs", "moon.rs"],
        ),
        "Go" => (
            &["go.mod", "go.sum", "main.go"],
            &["table.go", "read.go", "read_test.go"],
        ),
        "TypeScript" | "Svelte" => (
            &["package.json", "tsconfig.json"],
            &["index.ts", "page.tsx", "glow.css"],
        ),
        "Swift" => (&["Package.swift"], &["App.swift", "Timer.swift"]),
        "Python" => (
            &["pyproject.toml", "uv.lock"],
            &["__init__.py", "jobs.py", "store.py"],
        ),
        "Shell" => (&["install.sh"], &["prompt.zsh", "keys.zsh"]),
        _ => (&["Makefile"], &["main", "notes.txt"]),
    };
    let mut nodes = vec![node("src", leaf(source))];
    if dice(item, 2) == 0 {
        nodes.push(node("docs", leaf(&["start.md", "why.md"])));
    }
    nodes.push(node("tests", leaf(&["smoke.txt"])));
    nodes.extend(leaf(top));
    nodes.extend(leaf(&["LICENSE", "README.md"]));
    nodes
}
