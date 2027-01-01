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
        Info::new("files", "Files", Icon::glyph("\u{f016}"))
            .about("README, files and folders (read from the disk for each preview, no index)")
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
    use crate::tests::table;
    use navgator_core::{
        doc::{Block, Node},
        item::ItemId,
        memory::hear,
        plugin::Cancel,
    };
    use std::fs;

    /// Each tab of an item with its last preview, in short.
    fn shows(item: &Item) -> String {
        fn tree(nodes: &[Node]) -> String {
            let one = |node: &Node| match node.children.len() {
                0 => node.name.clone(),
                1..50 => format!("{}({})", node.name, tree(&node.children)),
                all => format!("{}({all}: {})", node.name, node.children[all - 1].name),
            };
            nodes.iter().map(one).collect::<Vec<_>>().join(" ")
        }
        let say = |block: &Block| match block {
            Block::Markdown { text, pictures, .. } => {
                assert!(item
                    .path
                    .as_ref()
                    .is_some_and(|path| path.starts_with(pictures.as_ref().unwrap())));
                format!("markdown {}", text.len())
            }
            Block::Lines { lines } => format!("lines {}", lines.len()),
            Block::Tree { nodes } => tree(nodes),
            Block::Note { text } => text.clone(),
            Block::Image { .. } => "picture".to_string(),
            other => panic!("{other:?}"),
        };
        let tabs = Files::default().tabs(item).into_iter().map(|tab| {
            let ask = |sink| Files::default().preview(item, &tab.id, sink);
            let said = match hear(&Cancel::default(), ask).last() {
                Ok(doc) => doc.blocks.iter().map(say).collect::<Vec<_>>().join(" + "),
                Err(problem) => problem.to_string(),
            };
            format!("{}: {said}", tab.title)
        });
        tabs.collect::<Vec<_>>().join("; ")
    }

    // spec: docs/specs/strangers.md#5
    #[test]
    fn a_folder_and_a_file_show_as_what_they_are() {
        let folder = tempfile::tempdir().expect("a folder");
        let top = folder.path();
        for (path, text) in [
            ("src/deep/er/and/on", "x".to_string()),
            ("node_modules/x/y", "x".to_string()),
            ("b.txt", "a\nb".to_string()),
            ("A.bin", "a\0b".to_string()),
            ("c.PNG", "\0".to_string()),
            (".DS_Store", "x".to_string()),
            ("README", "x".to_string()),
            ("Readme.md", "# Tide".to_string()),
            ("lines.rs", "x\n".repeat(2_001)),
            ("huge.md", "é".repeat(200_000)),
        ] {
            fs::create_dir_all(top.join(path).parent().expect("a folder")).expect("made");
            fs::write(top.join(path), text).expect("written");
        }
        fs::create_dir(top.join("many")).expect("made");
        (0..105).for_each(|at| fs::write(top.join(format!("many/{at:03}")), "").expect("written"));
        std::os::unix::fs::symlink(top, top.join("src/around")).expect("a link");
        let item = |word: &str, path: &str, facts: &[(&str, &str)]| {
            let mut item = Item::new(ItemId::new("x"), word, "tidepool");
            item.path = Some(top.join(path).to_string_lossy().into_owned());
            facts.iter().for_each(|(key, value)| item.add_fact(key, *value));
            item
        };
        let tree = "Files: many(101: and 5 more) node_modules src(deep(er(and)) around) A.bin b.txt c.PNG huge.md lines.rs README Readme.md";
        let names = ("files", "Cargo.toml\nREADME\nReadme.md\nreadme-old.md");
        let whole = item(kind::REPO, "", &[names]);
        assert_eq!(shows(&whole), format!("README: markdown 6; {tree}"));
        assert_eq!(shows(&item(kind::WORKTREE, "", &[])), tree);
        let main = top.join("src").to_string_lossy().into_owned();
        let bare = [("layout", "bare"), ("checkout", main.as_str())];
        assert_eq!(shows(&item(kind::REPO, "", &bare)), "Files: deep(er(and(on))) around");
        for [file, shown] in table(
            "
            b.txt | Text: lines 2
            A.bin | Text: Not a text file, 3 bytes
            c.PNG | Picture: picture
            lines.rs | Text: lines 2000 + This is only the start of 4 KB
            huge.md | Text: markdown 262144 + This is only the start of 400 KB
            ",
        ) {
            assert_eq!(shows(&item(kind::FILE, file, &[])), shown);
        }
        // Nobody ever writes to a pipe. To open one as a text would wait for ever.
        crate::git::fixture::pipe(&top.join("pipe.md"));
        assert!(shows(&item(kind::FILE, "pipe.md", &[])).contains("not a normal file"));
        assert!(shows(&item(kind::FILE, "gone", &[])).contains("Cannot read"));
        assert_eq!(shows(&item(kind::GROUP, "", &[])), "");
        assert_eq!(shows(&item(kind::REPO, "", &bare[..1])), "");
        assert_eq!(shows(&Item { path: None, ..whole }), "");
    }
}
