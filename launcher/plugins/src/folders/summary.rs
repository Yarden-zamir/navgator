//! What a group shows: its projects, the last used first.

use crate::paths;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row},
    item::Item,
};
use navgator_product::kind;
use std::cmp::Reverse;

const ROWS: usize = 60;

/// `below` has everything under the group, at any depth.
pub fn of(group: &Item, below: &[Item]) -> Doc {
    let facts = [
        (kind::REPO, "repo", "\u{f02a2}"),
        (kind::WORKTREE, "worktree", "\u{f418}"),
        (kind::FOLDER, "folder", "\u{f07b}"),
    ];
    let facts = facts.into_iter().filter_map(|(kind, word, icon)| {
        let count = below.iter().filter(|item| item.kind == kind).count();
        (count > 0).then(|| Fact::new(icon, paths::count(count, word)))
    });
    let inside = |item: &Item| {
        let id = item.id.clone();
        below.iter().filter(move |one| one.parent.as_ref() == Some(&id))
    };
    // The last change of an item or of anything right below it.
    let last = |item: &Item| inside(item).map(|one| one.changed).max().flatten().max(item.changed);
    let mut children = inside(group).map(|item| (last(item), item)).collect::<Vec<_>>();
    children.sort_by(|(left, one), (right, other)| {
        (Reverse(left), &one.name).cmp(&(Reverse(right), &other.name))
    });
    let rows = children.iter().take(ROWS).map(|(time, item)| {
        let trees = inside(item).filter(|one| one.kind == kind::WORKTREE).count();
        let mut about = Vec::from_iter((trees > 0).then(|| paths::count(trees, "worktree")));
        about.extend(item.about.clone());
        about.extend(time.map(paths::ago));
        let row = Row::new("", &item.name).about(about.join(" · ")).to(Link::Item(item.id.clone()));
        Row { icon: item.icon.clone(), ..row }
    });
    let mut blocks = vec![Block::facts(facts), Block::rows("", rows)];
    if children.len() > ROWS {
        blocks.push(Block::note(format!("and {} more", children.len() - ROWS)));
    }
    Doc::of(blocks)
}
