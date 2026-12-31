//! The folder `~/code`, in memory: what is in it, and what its files show.

use super::{
    data::{full_name, Made},
    dice,
    play::Play,
};
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Node, Row},
    item::Item,
    plugin::{Batch, Scan},
    problem::Problem,
};
use navgator_product::kind;
use std::sync::Arc;

pub struct Folders(pub Arc<Made>);

impl Play for Folders {
    fn scan(&self, scan: &Scan) -> Result<(u32, Vec<Batch>), Problem> {
        if scan.search.is_some() {
            return Ok((0, Vec::new()));
        }
        let path = scan.options["path"].as_str().unwrap_or_default();
        if path.trim_end_matches('/') != "~/code" {
            return Err(Problem::new(format!("Cannot look into {path}"))
                .because("This demo has only one folder, ~/code."));
        }
        let code = &self.0.code;
        Ok((0, vec![Batch::Put(code.items()), Batch::Gone(code.gone()), Batch::Complete]))
    }

    fn preview(&self, item: &Item, _: &str) -> Doc {
        let repos = self.0.code.inside(&item.id);
        let worktrees = repos.iter().map(|repo| self.0.code.inside(&repo.id).len()).sum::<usize>();
        let rows = repos.iter().map(|repo| {
            let about = repo.about.clone().unwrap_or_default();
            Row::new("\u{f401}", &repo.name).about(about).to(Link::Item(repo.id.clone()))
        });
        Doc::of([
            Block::facts([
                Fact::new("\u{f401}", format!("{} repos", repos.len())),
                Fact::new("\u{e725}", format!("{worktrees} worktrees")),
            ]),
            Block::rows("Repos", rows),
        ])
    }
}

/// README and files.
pub struct Files(pub Arc<Made>);

impl Play for Files {
    fn preview(&self, item: &Item, tab: &str) -> Doc {
        Doc::of([match tab {
            "readme" => {
                Block::Markdown { text: self.0.story(item).readme, base: None, pictures: None }
            }
            _ => Block::Tree { nodes: self.files(item) },
        }])
    }
}

impl Files {
    /// The files that a project in this language usually has.
    fn files(&self, item: &Item) -> Vec<Node> {
        if item.kind == kind::FOLDER {
            return leaves(["boarding-pass.pdf", "map-of-the-harbour.png", "invoice-0042.pdf"]);
        }
        let repo = full_name(item).and_then(|name| self.0.repo(&name));
        let lang = repo.as_ref().and_then(|repo| repo.fact("lang")).unwrap_or_default();
        let files = &self.0.usual.files;
        let (source, top) = files.get(lang).unwrap_or(&files["other"]);
        let mut nodes = vec![node("src", leaves(source))];
        if dice(item, 2) == 0 {
            nodes.push(node("docs", leaves(["start.md", "why.md"])));
        }
        nodes.push(node("tests", leaves(["smoke.txt"])));
        nodes.extend(leaves(top));
        nodes.extend(leaves(["LICENSE", "README.md"]));
        nodes
    }
}

fn node(name: &str, children: Vec<Node>) -> Node {
    Node { name: name.to_string(), path: None, folder: !children.is_empty(), children }
}

fn leaves(names: impl IntoIterator<Item = impl AsRef<str>>) -> Vec<Node> {
    names.into_iter().map(|name| node(name.as_ref(), Vec::new())).collect()
}
