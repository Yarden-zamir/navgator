//! What is in a folder: its README, its files, and one file as text.

pub mod text;
mod tree;

use navgator_core::{
    doc::Doc,
    item::{Icon, Item},
    plugin::{Info, Plugin, Sink, Tab},
    problem::Problem,
};
use navgator_product::kind;
use std::path::Path;

const README: &str = "readme";
const TREE: &str = "tree";
const TEXT: &str = "text";

#[derive(Default)]
pub struct Files {}

/// The folder with the files of an item. For a bare repo that is its main
/// worktree, because the folder itself has only git's own files.
fn folder(item: &Item) -> Option<&Path> {
    let own = item.path.as_deref().filter(|_| item.fact("layout") != Some("bare"));
    item.fact("checkout").or(own).map(Path::new)
}

/// The best README among the names that the item carries.
fn readme(item: &Item) -> Option<&str> {
    let names = item.fact("files")?.split('\n');
    let ranked = names.filter_map(|name| {
        let lower = name.to_lowercase();
        let end = lower.strip_prefix("readme")?;
        // Without an ending it is text, so any Markdown is better.
        let ends = [".md", ".markdown", ".mdx", ".txt", ".rst", ".org", ".adoc", ""];
        Some((ends.iter().position(|have| *have == end)?, name))
    });
    ranked.min().map(|(_, name)| name)
}

impl Plugin for Files {
    fn info(&self) -> Info {
        Info {
            id: "files".to_string(),
            name: "Files".to_string(),
            about: "README, files and folders (read from the disk for each preview, no index)"
                .to_string(),
            icon: Icon::glyph("\u{f016}"),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let kind = item.kind.as_str();
        if item.path.is_none() || kind == kind::GROUP {
            // The folders plugin shows what a group has.
            return Vec::new();
        }
        if item.is_file() {
            let picture = item.path.as_deref().is_some_and(|path| text::is_picture(path.as_ref()));
            let (title, sign) =
                if picture { ("Picture", "\u{f03e}") } else { ("Text", "\u{f0f6}") };
            return vec![Tab::new(TEXT, title, sign).rank(50)];
        }
        if folder(item).is_none() {
            return Vec::new();
        }
        let mut tabs = Vec::new();
        if readme(item).is_some() {
            // In a worktree, what changed comes before what it is.
            let rank = if kind == kind::WORKTREE { 30 } else { 50 };
            tabs.push(Tab::new(README, "README", "\u{f02d}").rank(rank));
        }
        tabs.push(Tab::new(TREE, "Files", "\u{f07c}").rank(20));
        tabs
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let place = if tab == TEXT { item.path.as_deref().map(Path::new) } else { folder(item) };
        let Some(place) = place else {
            return sink.done(Err(Problem::new(format!("{} has no files here", item.name))));
        };
        match (tab, readme(item)) {
            (TEXT, _) => sink.end(text::of(place)),
            (README, Some(name)) => sink.end(text::of(&place.join(name))),
            (README, None) => {
                sink.done(Err(Problem::new(format!("{} has no README", item.name)).try_again()))
            }
            _ => sink.end_with(|out| tree::show(place, out)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::item::{flag, ItemId};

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
        assert_eq!(readme(&item(kind::REPO, &[("files", "README\nmain.rs")])), Some("README"));
        assert_eq!(tabs(&item(kind::WORKTREE, &[])), ["tree"]);
        assert_eq!(tabs(&item(kind::FILE, &[])), ["text"]);
        let mut note = item("note", &[]);
        note.flags.insert(flag::FILE.to_string());
        assert_eq!(tabs(&note), ["text"]);
        note.path = Some("/code/tide.PNG".to_string());
        assert_eq!(Files::default().tabs(&note)[0].title, "Picture");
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
