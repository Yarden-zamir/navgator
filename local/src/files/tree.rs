//! A folder as a tree. It looks at each level before the next one, so a limit
//! cuts the depth and not the end of the alphabet.

use super::paths;
use navgator_core::{
    doc::{Block, Doc, Node},
    plugin::{Cancel, Sink},
    problem::Problem,
};
use std::{
    collections::VecDeque,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const DEEP: usize = 4;
const NODES: usize = 800;
/// Of one folder. The rest is a line that says how many.
const WIDE: usize = 100;
const TIME: Duration = Duration::from_millis(400);

pub fn show(folder: &Path, sink: &Sink<Doc>) -> Result<(), Problem> {
    let no = |error: io::Error| {
        Problem::new(format!("Cannot list {}", paths::show(folder)))
            .because(error)
            .try_again()
    };
    // The first level is there at once, whatever is below.
    let (first, _) = tree(folder, 1, &sink.cancel).map_err(no)?;
    if first.is_empty() {
        let text = "This folder is empty".to_string();
        sink.put(Doc::of([Block::Note { text }]));
        return Ok(());
    }
    sink.put(Doc::of([Block::Tree { nodes: first }]));
    let (nodes, cut) = tree(folder, DEEP, &sink.cancel).map_err(no)?;
    let mut blocks = vec![Block::Tree { nodes }];
    if cut {
        let text = "This is a big folder, so the deeper levels are not all here".to_string();
        blocks.push(Block::Note { text });
    }
    sink.put(Doc::of(blocks));
    Ok(())
}

/// Folders that a program filled, and what git keeps for itself.
fn is_closed(name: &str) -> bool {
    matches!(
        name,
        ".git" | ".bare" | "node_modules" | "target" | "__pycache__" | "venv" | "dist" | "build"
    ) || name.starts_with('.') && name != ".github"
        || name.ends_with(".app")
        || name.ends_with(".xcodeproj")
}

struct Found {
    node: Node,
    parent: Option<usize>,
}

/// The nodes, and whether a limit left something out.
fn tree(folder: &Path, deep: usize, cancel: &Cancel) -> io::Result<(Vec<Node>, bool)> {
    let end = Instant::now() + TIME;
    let mut all = Vec::<Found>::new();
    let mut next = VecDeque::from([(folder.to_path_buf(), None::<usize>, 1)]);
    let mut cut = false;
    while let Some((path, parent, depth)) = next.pop_front() {
        if cancel.is_cancelled() || all.len() >= NODES || Instant::now() > end {
            cut = true;
            break;
        }
        let names = match list(&path) {
            Ok(names) => names,
            Err(error) if parent.is_none() => return Err(error),
            Err(error) => {
                let text = format!("cannot look inside: {error}");
                all.push(note(text, parent));
                continue;
            }
        };
        let more = names.len().saturating_sub(WIDE);
        for (is_file, name) in names.into_iter().take(WIDE) {
            let path = path.join(&name);
            if !is_file && depth < deep && !is_closed(&name) {
                next.push_back((path.clone(), Some(all.len()), depth + 1));
            }
            let node = Node {
                name,
                path: Some(path.to_string_lossy().into_owned()),
                folder: !is_file,
                children: Vec::new(),
            };
            all.push(Found { node, parent });
        }
        if more > 0 {
            all.push(note(format!("and {more} more"), parent));
        }
    }
    // From the end, so each node has its children before it moves.
    let mut top = Vec::new();
    while let Some(Found { mut node, parent }) = all.pop() {
        node.children.reverse();
        match parent {
            Some(parent) => all[parent].node.children.push(node),
            None => top.push(node),
        }
    }
    top.reverse();
    Ok((top, cut))
}

fn note(name: String, parent: Option<usize>) -> Found {
    let node = Node {
        name,
        path: None,
        folder: false,
        children: Vec::new(),
    };
    Found { node, parent }
}

/// Folders first, each part by name.
fn list(path: &PathBuf) -> io::Result<Vec<(bool, String)>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name != ".DS_Store" {
            // A link stays closed, because it can lead around in circles.
            names.push((!entry.file_type()?.is_dir(), name));
        }
    }
    names.sort_by_cached_key(|(is_file, name)| (*is_file, name.to_lowercase()));
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(nodes: &[Node]) -> Vec<&str> {
        nodes.iter().map(|node| node.name.as_str()).collect()
    }

    #[test]
    fn folders_come_first_and_big_ones_end() {
        let folder = tempfile::tempdir().expect("a folder");
        let root = folder.path();
        for path in [
            "src/deep/er/and/on",
            "node_modules/x",
            ".git/objects",
            "many",
        ] {
            fs::create_dir_all(root.join(path)).expect("a folder");
        }
        for path in ["b.txt", "A.txt", "src/lib.rs", ".DS_Store"] {
            fs::write(root.join(path), "").expect("written");
        }
        for number in 0..WIDE + 5 {
            fs::write(root.join(format!("many/{number:03}")), "").expect("written");
        }
        std::os::unix::fs::symlink(root, root.join("src/around")).expect("a link");
        let (nodes, cut) = tree(root, DEEP, &Cancel::default()).expect("readable");
        assert!(!cut);
        assert_eq!(
            names(&nodes),
            [".git", "many", "node_modules", "src", "A.txt", "b.txt"]
        );
        assert!(nodes[0].children.is_empty() && nodes[2].children.is_empty());
        assert_eq!(nodes[1].children.len(), WIDE + 1);
        assert_eq!(nodes[1].children[WIDE].name, "and 5 more");
        let src = &nodes[3].children;
        assert_eq!(names(src), ["deep", "around", "lib.rs"]);
        let last = &src[0].children[0].children[0];
        assert_eq!((last.name.as_str(), last.children.len()), ("and", 0));
        assert!(tree(&root.join("missing"), 1, &Cancel::default()).is_err());
    }
}
