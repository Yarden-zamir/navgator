//! What a group shows: its projects, the last used first.

use crate::files::paths;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Tone},
    item::{kind, Icon, Item},
};

const ROWS: usize = 60;

/// `below` has everything under the group, at any depth.
pub fn of(group: &Item, below: &[Item]) -> Doc {
    let of_kind = |word: &str| below.iter().filter(|item| item.kind == word).count();
    let facts = [
        (of_kind(kind::REPO), "repo", "\u{f02a2}"),
        (of_kind(kind::WORKTREE), "worktree", "\u{f418}"),
        (of_kind(kind::FOLDER), "folder", "\u{f07b}"),
    ];
    let facts = facts.into_iter().filter(|(count, ..)| *count > 0);
    let facts = facts.map(|(count, word, icon)| Fact {
        icon: Some(Icon::Glyph(icon.to_string())),
        text: paths::count(count, word),
    });
    let mut children = below
        .iter()
        .filter(|item| item.parent.as_ref() == Some(&group.id))
        .map(|item| (last(item, below), item))
        .collect::<Vec<_>>();
    children.sort_by(|(left, one), (right, other)| {
        right.cmp(left).then_with(|| one.name.cmp(&other.name))
    });
    let more = children.len().saturating_sub(ROWS);
    let rows = children.iter().take(ROWS).map(|(time, item)| {
        let trees = below
            .iter()
            .filter(|one| one.kind == kind::WORKTREE && one.parent.as_ref() == Some(&item.id));
        let trees = trees.count();
        let mut about = Vec::new();
        if trees > 0 {
            about.push(paths::count(trees, "worktree"));
        }
        about.extend(item.about.clone());
        about.extend(time.map(paths::ago));
        Row {
            icon: item.icon.clone(),
            text: item.name.clone(),
            about: Some(about.join(" · ")).filter(|about| !about.is_empty()),
            tone: Tone::Plain,
            to: Some(Link::Item(item.id.clone())),
        }
    });
    let mut blocks = vec![
        Block::Facts {
            facts: facts.collect(),
        },
        Block::Rows {
            title: None,
            rows: rows.collect(),
        },
    ];
    if more > 0 {
        blocks.push(Block::Note {
            text: format!("and {more} more"),
        });
    }
    Doc::of(blocks)
}

/// The last change of an item or of anything right below it.
fn last(item: &Item, all: &[Item]) -> Option<i64> {
    let below = all
        .iter()
        .filter(|one| one.parent.as_ref() == Some(&item.id));
    below
        .map(|one| one.changed)
        .max()
        .flatten()
        .max(item.changed)
}
