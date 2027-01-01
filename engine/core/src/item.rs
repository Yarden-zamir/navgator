//! One thing that the user can find and open.

// spec: docs/specs/items.md

use crate::doc::Tone;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

/// Stable across scans and restarts, for example `path:/x/y` or
/// `github:owner/name`. The part before the first `:` is free for a plugin.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ItemId(pub Arc<str>);

impl Default for ItemId {
    fn default() -> Self {
        Self::new("")
    }
}

impl ItemId {
    pub fn new(text: impl AsRef<str>) -> Self {
        Self(text.as_ref().into())
    }

    /// The id of something on this disk.
    pub fn path(path: &str) -> Self {
        Self(format!("path:{path}").into())
    }

    /// Where it is, when it is something on this disk.
    pub fn on_disk(&self) -> Option<&str> {
        self.0.strip_prefix("path:")
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ItemId {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(&self.0)
    }
}

/// What a thing is called wherever it comes from: its id, a name that its
/// sources share, such as `git:github.com/owner/name`, or a `path:`. Only
/// [`crate::catalog::Catalog::named`] tells which item it is, so a name is
/// never an id.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Name(Arc<str>);

impl Name {
    /// Something in this folder, or in the nearest one above that is an item.
    pub fn path(path: &str) -> Self {
        ItemId::path(path).into()
    }
}

impl std::ops::Deref for Name {
    type Target = str;

    fn deref(&self) -> &str {
        &self.0
    }
}

impl From<ItemId> for Name {
    fn from(id: ItemId) -> Self {
        Self(id.0)
    }
}

impl From<String> for Name {
    fn from(text: String) -> Self {
        Self(text.into())
    }
}

impl From<&str> for Name {
    fn from(text: &str) -> Self {
        Self(text.into())
    }
}

impl PartialEq<&str> for Name {
    fn eq(&self, text: &&str) -> bool {
        *self.0 == **text
    }
}

/// The kinds that the engine treats in a way of their own. Every plugin brings
/// more, and says what they are with a [`crate::plugin::Kind`].
pub mod kind {
    /// Only holds other items, such as an owner folder.
    pub const GROUP: &str = "group";
    /// Holds things of one sort, such as the apps of this Mac. It stays folded
    /// at the top of the list, and a search looks through it as if it was not
    /// there.
    pub const SHELF: &str = "shelf";
    pub const FOLDER: &str = "folder";
    pub const FILE: &str = "file";
    /// Enter unfolds it, and what is done with it would be for all it holds.
    pub fn only_holds(kind: &str) -> bool {
        matches!(kind, GROUP | SHELF)
    }
}

/// Words for `Item::flags`, which `is:` finds.
pub mod flag {
    pub const LOCAL: &str = "local";
    pub const REMOTE: &str = "remote";
    pub const MINE: &str = "mine";
    /// Nobody works on it any more, so its line is quiet.
    pub const ARCHIVED: &str = "archived";
    /// It has nothing of its own to open, only what it holds.
    pub const HOLLOW: &str = "hollow";
    /// It runs now.
    pub const RUNNING: &str = "running";
    /// The user wants it to stay, so it comes first on its shelf.
    pub const KEPT: &str = "kept";
    /// Its path is one file, whatever its kind is.
    pub const FILE: &str = "file";
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Icon {
    /// A Nerd Font glyph or an emoji.
    Glyph(String),
    /// A picture on the web, such as an avatar or a favicon.
    Url(String),
    File(String),
    /// A macOS app: its bundle id, name or path.
    App(String),
}

impl Icon {
    /// A sign of the icon font, or none when it is empty.
    pub fn glyph(sign: &str) -> Option<Self> {
        (!sign.is_empty()).then(|| Self::Glyph(sign.to_string()))
    }
}

/// How near an item is. Nearer items win between equal matches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tier {
    /// Ready to open now, such as a folder on this disk.
    #[default]
    Here,
    Mine,
    /// Something of a group that the user belongs to.
    Ours,
    Others,
}

/// The website of an item, such as the homepage of a repo.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    pub url: String,
    /// The preview may load it without a click. Loading tells the site the
    /// address of the user, so only trust the user's own sites.
    #[serde(default)]
    pub trusted: bool,
}

/// How it goes with an item, such as the checks of a pull request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub tone: Tone,
    /// A word or two, such as "checks fail".
    #[serde(default)]
    pub text: String,
}

/// Words that are in a thing, such as those in a picture. They can be private,
/// so they only are in memory: no list on the disk, no output and no message
/// has them.
#[derive(Clone, PartialEq, Eq)]
pub struct Inside {
    text: Arc<str>,
    says: &'static str,
}

impl Inside {
    /// `says` tells on a line that the search found something in here.
    pub fn new(text: &str, says: &'static str) -> Self {
        Self { text: text.into(), says }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn says(&self) -> &'static str {
        self.says
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

impl fmt::Debug for Inside {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} bytes", self.text.len())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: ItemId,
    /// The logical parent: a worktree belongs to its repo, wherever its folder
    /// is. An unknown parent makes the item a root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<ItemId>,
    /// One of `kind` or a word of the plugin.
    pub kind: String,
    pub name: String,
    /// A quiet part before the name, such as the owner of a repo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    /// One line that says what this is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub about: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<Icon>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Its page, such as the repo on GitHub.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<Site>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub flags: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// Anything else that a query can ask for, such as `lang` or `stars`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub facts: BTreeMap<String, String>,
    /// Unix seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opened: Option<i64>,
    #[serde(default)]
    pub tier: Tier,
    /// Names that this thing has in every source, such as
    /// `git:github.com/owner/name`. Items that share one become one item; the
    /// one with the lowest tier keeps its id and the others fill its gaps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub same_as: Vec<Name>,
    /// What it hangs on when `parent` is not there, the best first: an id or
    /// one of the names of `same_as`. A `path:` also means the nearest item
    /// above that place. So a plugin needs to know no other one. The first is
    /// its home, see [`Self::home`]; it is empty for what has none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<Name>,
    /// Other things that it is about, named the same way. Both show each other.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<Name>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    /// One side of what it hangs on, such as the pull request of a worktree. It
    /// stands on that line, as long as it is the only one of its kind there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub part: bool,
    /// A record and not a place to go to, such as an old issue. It shows in a
    /// search, in a preview and inside of what it hangs on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub aside: bool,
    /// Words that a search finds and nobody else hears of.
    #[serde(skip)]
    pub inside: Option<Inside>,
    /// The sources that brought it. The host fills this and `above` in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<String>,
    /// The names of everything above it, the nearest last.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub above: Vec<String>,
}

impl Item {
    /// Whether its path is one file and no folder.
    pub fn is_file(&self) -> bool {
        self.kind == kind::FILE || self.flags.contains(flag::FILE)
    }

    pub fn new(id: ItemId, kind: &str, name: impl Into<String>) -> Self {
        Self { id, kind: kind.to_string(), name: name.into(), ..Self::default() }
    }

    /// What it lives in, such as the worktree of a pull request. An issue only
    /// hangs on its repo and has none.
    pub fn home(&self) -> Option<&Name> {
        self.on.first().filter(|name| !name.is_empty())
    }

    pub fn fact(&self, key: &str) -> Option<&str> {
        self.facts.get(key).map(String::as_str)
    }

    pub fn is(&self, flag: &str) -> bool {
        self.flags.contains(flag)
    }

    /// What tells this copy apart (`fact`, see [`crate::plugin::Kind::copies`]),
    /// when its name does not say it. `feat/reef` in `reef`, `feat-reef` or
    /// `tide.reef` needs no words.
    pub fn other_name(&self, fact: &str) -> Option<&str> {
        let other = self.facts.get(fact)?;
        let last = other.rsplit('/').next().unwrap_or(other);
        let told = [last, &other.replace('/', "-")]
            .iter()
            .any(|word| self.name == **word || self.name.ends_with(&format!(".{word}")));
        (!told).then_some(other)
    }

    /// The last time that this thing mattered: opened here or changed.
    pub fn recent(&self) -> Option<i64> {
        self.opened.max(self.changed)
    }

    /// The time that a word of the search asks for.
    pub(crate) fn time(&self, word: &str) -> Option<i64> {
        match word {
            "changed" => self.changed,
            "created" => self.created,
            "opened" => self.opened,
            "recent" => self.recent(),
            _ => None,
        }
    }

    /// Fill what is missing here from the same thing of another source.
    pub fn absorb(&mut self, other: &Item) {
        fn fill<T: Clone>(mine: &mut Option<T>, theirs: &Option<T>) {
            if mine.is_none() {
                mine.clone_from(theirs);
            }
        }
        fill(&mut self.prefix, &other.prefix);
        fill(&mut self.about, &other.about);
        fill(&mut self.icon, &other.icon);
        fill(&mut self.path, &other.path);
        fill(&mut self.url, &other.url);
        fill(&mut self.site, &other.site);
        fill(&mut self.created, &other.created);
        fill(&mut self.state, &other.state);
        fill(&mut self.inside, &other.inside);
        // One source that wants it in the list is enough.
        self.aside &= other.aside;
        self.part |= other.part;
        self.changed = self.changed.max(other.changed);
        self.opened = self.opened.max(other.opened);
        self.flags.extend(other.flags.iter().cloned());
        if self.tier == Tier::Here {
            self.flags.remove(flag::REMOTE);
        }
        for (key, value) in &other.facts {
            self.facts.entry(key.clone()).or_insert_with(|| value.clone());
        }
        add_new(&mut self.tags, &other.tags);
        add_new(&mut self.same_as, &other.same_as);
        add_new(&mut self.on, &other.on);
        add_new(&mut self.links, &other.links);
        add_new(&mut self.sources, &other.sources);
    }
}

/// Add what is not there yet.
pub(crate) fn add_new<T: Clone + PartialEq>(all: &mut Vec<T>, more: &[T]) {
    for one in more {
        if !all.contains(one) {
            all.push(one.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/items.md#12
    #[test]
    fn what_is_inside_leaves_the_memory_in_no_way() {
        let mut item = Item::new(ItemId::new("x"), "picture", "reef");
        item.inside = Some(Inside::new("a lantern", "In the picture"));
        let text = serde_json::to_string(&item).expect("it is JSON");
        assert!(!format!("{text} {item:?}").contains("lantern"));
        let back = serde_json::from_str::<Item>(&text).expect("an item");
        assert_eq!(back.inside, None);
    }

    // spec: docs/specs/items.md#10
    #[test]
    fn a_copy_whose_name_hides_what_it_is_says_so() {
        for (name, branch, other) in [
            ("main", "vk-devenv", true),
            ("main", "main", false),
            ("reef", "feat/reef", false),
            ("feat-reef", "feat/reef", false),
            ("tide.reef", "feat/reef", false),
            ("tree2", "feat/reef", true),
        ] {
            let mut item = Item::new(ItemId::new("x"), "copy", name);
            assert_eq!(item.other_name("branch"), None, "it does not say");
            item.facts.insert("branch".to_string(), branch.to_string());
            assert_eq!(item.other_name("branch"), other.then_some(branch), "{name}");
        }
    }
}
