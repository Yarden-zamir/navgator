//! What is in a folder: its README, its files, and one file as text.

pub mod paths;
mod text;
mod tree;

use navgator_core::{
    doc::Doc,
    item::{kind, Icon, Item},
    plugin::{Info, Plugin, Sink, Tab},
    problem::Problem,
};
use std::path::Path;

const README: &str = "readme";
const TREE: &str = "tree";
const TEXT: &str = "text";

#[derive(Default)]
pub struct Files {}

/// The folder with the files of an item. For a bare repo that is its main
/// worktree, because the folder itself has only git's own files.
fn folder(item: &Item) -> Option<&Path> {
    let bare = item
        .facts
        .get("layout")
        .is_some_and(|layout| layout == "bare");
    let path = match item.facts.get("checkout") {
        Some(checkout) => Some(checkout),
        None if bare => None,
        None => item.path.as_ref(),
    };
    path.map(Path::new)
}

/// The best README among the names that the item carries.
fn readme(item: &Item) -> Option<&str> {
    let names = item.facts.get("files")?.split('\n');
    let mut found = names
        .filter_map(|name| {
            let lower = name.to_lowercase();
            let end = lower.strip_prefix("readme")?;
            let place = [
                "",
                ".md",
                ".markdown",
                ".mdx",
                ".txt",
                ".rst",
                ".org",
                ".adoc",
            ]
            .iter()
            .position(|have| *have == end)?;
            // Without an ending it is text, so any Markdown is better.
            Some((if place == 0 { 9 } else { place }, name))
        })
        .collect::<Vec<_>>();
    found.sort();
    found.first().map(|(_, name)| *name)
}

fn tab(id: &str, title: &str, icon: &str, rank: i32) -> Tab {
    Tab {
        id: id.to_string(),
        title: title.to_string(),
        icon: Some(Icon::Glyph(icon.to_string())),
        rank,
        ..Tab::default()
    }
}

impl Plugin for Files {
    fn info(&self) -> Info {
        Info {
            id: "files".to_string(),
            name: "Files".to_string(),
            about: "README, files and folders".to_string(),
            icon: Some(Icon::Glyph("\u{f016}".to_string())),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let kind = item.kind.as_str();
        if item.path.is_none() || kind == kind::GROUP {
            // The folders plugin shows what a group has.
            return Vec::new();
        }
        if kind == kind::FILE {
            return vec![tab(TEXT, "Text", "\u{f0f6}", 50)];
        }
        if folder(item).is_none() {
            return Vec::new();
        }
        let mut tabs = Vec::new();
        if readme(item).is_some() {
            // In a worktree, what changed comes before what it is.
            let rank = if kind == kind::WORKTREE { 30 } else { 50 };
            tabs.push(tab(README, "README", "\u{f02d}", rank));
        }
        tabs.push(tab(TREE, "Files", "\u{f07c}", 20));
        tabs
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let result = self.show(item, tab, &sink);
        sink.done(result);
    }
}

impl Files {
    fn show(&self, item: &Item, tab: &str, sink: &Sink<Doc>) -> Result<(), Problem> {
        let gone = || Problem::new(format!("{} has no files here", item.name));
        match tab {
            TEXT => {
                let path = item.path.as_ref().ok_or_else(gone)?;
                sink.put(text::of(Path::new(path))?);
            }
            README => {
                let folder = folder(item).ok_or_else(gone)?;
                let name = readme(item).ok_or_else(|| {
                    Problem::new(format!("{} has no README", item.name)).try_again()
                })?;
                sink.put(text::of(&folder.join(name))?);
            }
            _ => tree::show(folder(item).ok_or_else(gone)?, sink)?,
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::item::ItemId;

    fn item(word: &str, facts: &[(&str, &str)]) -> Item {
        let mut item = Item::new(ItemId::path("/code/tidepool"), word, "tidepool");
        item.path = Some("/code/tidepool".to_string());
        for (key, value) in facts {
            item.facts.insert((*key).to_string(), (*value).to_string());
        }
        item
    }

    #[test]
    fn tabs_fit_the_item() {
        let tabs = |item: &Item| {
            let tabs = Files::default().tabs(item);
            tabs.into_iter().map(|tab| tab.id).collect::<Vec<_>>()
        };
        let files = ("files", "Cargo.toml\nREADME\nReadme.md\nreadme-old.md");
        assert_eq!(tabs(&item(kind::REPO, &[files])), ["readme", "tree"]);
        assert_eq!(readme(&item(kind::REPO, &[files])), Some("Readme.md"));
        assert_eq!(tabs(&item(kind::WORKTREE, &[])), ["tree"]);
        assert_eq!(tabs(&item(kind::FILE, &[])), ["text"]);
        assert!(tabs(&item(kind::GROUP, &[])).is_empty());
        assert!(tabs(&item(kind::REPO, &[("layout", "bare")])).is_empty());
        let bare = item(kind::REPO, &[("layout", "bare"), ("checkout", "/x/main")]);
        assert_eq!(tabs(&bare), ["tree"]);
        assert_eq!(folder(&bare), Some(Path::new("/x/main")));
        let mut away = item(kind::REPO, &[files]);
        away.path = None;
        assert!(tabs(&away).is_empty());
    }
}
