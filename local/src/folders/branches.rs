//! Branches without a checkout. There can be thousands, so they come only
//! when a search asks for them.

use crate::git::read::{Layout, Repo};
use navgator_core::{
    item::{flag, kind, Item, ItemId},
    plugin::Cancel,
    query::{Around, Query, Test},
};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashMap, HashSet},
};

/// More than this helps nobody; another letter in the search does.
const MOST: usize = 200;
/// Shorter words are in almost every branch.
const LETTERS: usize = 3;

pub fn search(
    items: &BTreeMap<ItemId, Item>,
    repos: &[(Repo, ItemId)],
    text: &str,
    source: &str,
    cancel: &Cancel,
) -> Vec<Item> {
    let query = Query::parse(text);
    let words = query.words().map(str::to_lowercase).collect::<Vec<_>>();
    let asked = query.terms.iter().any(|term| {
        !term.not && matches!(&term.test, Test::Kind(kinds) if kinds.iter().any(|one| one == kind::BRANCH))
            || !term.not && matches!(&term.test, Test::Is(one) if one == kind::BRANCH)
    });
    if !asked && !words.iter().any(|word| word.chars().count() >= LETTERS) {
        return Vec::new();
    }
    let sources = [source.to_string()];
    let mut found = Vec::new();
    // Two clones of one repo share their branches: a branch that is open in
    // one of them needs no worktree in the other. The clone where the user
    // keeps worktrees comes first, so a new one goes there.
    let mut open = HashMap::<_, HashSet<String>>::new();
    let mut trees = HashMap::<&ItemId, usize>::new();
    for item in items.values() {
        let of = match &item.parent {
            Some(parent) if item.kind == kind::WORKTREE => parent,
            _ => &item.id,
        };
        *trees.entry(of).or_default() += usize::from(*of != item.id);
        if let (Some(branch), Some(repo)) = (item.facts.get("branch"), items.get(of)) {
            let open = open.entry(same(repo)).or_default();
            open.insert(branch.clone());
        }
    }
    let mut repos = repos.iter().collect::<Vec<_>>();
    repos.sort_by_key(|(repo, id)| {
        let trees = trees.get(id).copied().unwrap_or(0);
        (repo.layout == Layout::Clone, Reverse(trees))
    });
    for (repo, id) in repos {
        if cancel.is_cancelled() {
            break;
        }
        let Some(parent) = items.get(id) else {
            continue;
        };
        let mut above = Vec::from_iter(
            parent
                .prefix
                .as_ref()
                .map(|prefix| prefix.trim_end_matches('/').to_string()),
        );
        above.push(parent.name.clone());
        let around = Around {
            now: 0,
            sources: &sources,
            above: &above,
        };
        let place = above.join("/").to_lowercase();
        let fits = |branch: &str| {
            let branch = branch.to_lowercase();
            // One word can name the repo, but not all of them.
            words
                .iter()
                .all(|word| branch.contains(word) || place.contains(word))
                && (asked || words.iter().any(|word| branch.contains(word)))
        };
        let seen = open.entry(same(parent)).or_default();
        let (local, remote) = (repo.refs("refs/heads/"), repo.refs("refs/remotes/"));
        let local = local
            .iter()
            .filter_map(|name| Some((None, name.strip_prefix("refs/heads/")?)));
        let remote = remote.iter().filter_map(|name| {
            let (remote, branch) = name.strip_prefix("refs/remotes/")?.split_once('/')?;
            Some((Some(remote), branch))
        });
        for (remote, branch) in local.chain(remote) {
            if !fits(branch) || seen.contains(branch) {
                continue;
            }
            let item = item(repo, parent, remote, branch);
            if query.filters(&item, around) {
                found.push(item);
                seen.insert(branch.to_string());
            }
            if found.len() == MOST {
                return found;
            }
        }
    }
    found
}

/// What two clones of one repo have in common.
fn same(repo: &Item) -> &str {
    let name = repo.same_as.first().map(String::as_str);
    name.unwrap_or(repo.id.as_str())
}

fn item(repo: &Repo, parent: &Item, remote: Option<&str>, branch: &str) -> Item {
    let root = repo.root.to_string_lossy();
    let id = ItemId::new(format!("branch:{root}#{branch}"));
    let mut item = Item::new(id, kind::BRANCH, branch);
    item.parent = Some(parent.id.clone());
    item.facts.insert("branch".to_string(), branch.to_string());
    // The git plugin finds the repo with this.
    item.facts.insert("repo".to_string(), root.into_owned());
    match remote {
        Some(remote) => {
            item.flags.insert(flag::REMOTE.to_string());
            item.facts.insert("remote".to_string(), remote.to_string());
            if repo.remote_name() == Some(remote) {
                item.url = repo.remote().and_then(|remote| remote.branch_page(branch));
            }
        }
        None => {
            item.url = repo.remote().and_then(|remote| remote.page());
            item.flags.insert(flag::LOCAL.to_string());
        }
    }
    item
}
