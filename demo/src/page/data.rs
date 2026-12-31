//! The made-up projects as items, and what their previews tell.

use crate::{Demo, NOW};
use navgator_core::{
    item::{Icon, Item, ItemId, Site, Tier},
    plugin::values,
    sync::Held,
};
use navgator_product::{flag, kind};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Mutex};

const DAY: f64 = 86_400.;

/// `projects.toml`.
#[derive(Deserialize)]
struct File {
    repos: Vec<Repo>,
    far: Vec<Repo>,
    stories: BTreeMap<String, Story>,
    usual: Usual,
}

#[derive(Deserialize)]
struct Repo {
    /// `owner/name`.
    name: String,
    about: String,
    lang: String,
    stars: u32,
    days: f64,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    tier: Tier,
    #[serde(default)]
    site: bool,
    #[serde(default)]
    away: bool,
    #[serde(default)]
    worktrees: Vec<(String, String, i64, u32)>,
}

/// What the previews of a repo show.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Story {
    site: Option<String>,
    pub readme: String,
    pub commits: Vec<String>,
    /// Number, title, branch and how its checks went.
    pub pulls: Vec<(String, String, String, String)>,
    pub issues: Vec<(String, String)>,
}

/// For a repo without a story.
#[derive(Deserialize)]
pub struct Usual {
    commits: Vec<String>,
    /// State, file, lines more and lines less.
    pub changes: Vec<(String, String, u32, u32)>,
    /// By language: what is in `src`, and what is beside it.
    pub files: BTreeMap<String, (Vec<String>, Vec<String>)>,
}

/// Items that an action can change, until the page loads again.
#[derive(Default)]
pub struct Shelf {
    items: Mutex<Vec<Item>>,
    /// A scan of some folders tells only this way that something is not there.
    gone: Mutex<Vec<ItemId>>,
}

impl Shelf {
    pub fn items(&self) -> Vec<Item> {
        self.items.held().clone()
    }

    pub fn gone(&self) -> Vec<ItemId> {
        self.gone.held().clone()
    }

    pub fn get(&self, id: &ItemId) -> Option<Item> {
        self.items.held().iter().find(|item| item.id == *id).cloned()
    }

    pub fn inside(&self, id: &ItemId) -> Vec<Item> {
        let items = self.items.held();
        items.iter().filter(|item| item.parent.as_ref() == Some(id)).cloned().collect()
    }

    /// Add a thing, or put it in the place of the one with its id.
    pub fn put(&self, item: Item) {
        self.gone.held().retain(|id| *id != item.id);
        let mut items = self.items.held();
        match items.iter_mut().find(|old| old.id == item.id) {
            Some(old) => *old = item,
            None => items.push(item),
        }
    }

    /// Change a thing that is here.
    pub fn change(&self, id: &ItemId, change: impl FnOnce(&mut Item)) {
        if let Some(item) = self.items.held().iter_mut().find(|item| item.id == *id) {
            change(item);
        }
    }

    pub fn remove(&self, id: &ItemId) {
        self.items.held().retain(|item| item.id != *id);
        self.gone.held().push(id.clone());
    }
}

/// All projects of the page.
pub struct Made {
    /// On the disk, in `/code`.
    pub code: Shelf,
    /// Only on GitHub.
    pub github: Shelf,
    /// Only a live search finds these.
    pub far: Vec<Item>,
    pub usual: Usual,
    stories: BTreeMap<String, Story>,
}

/// `owner/name` of a repo or of anything inside it.
pub fn full_name(item: &Item) -> Option<String> {
    let mut names = item.same_as.iter();
    if let Some(name) = names.find_map(|name| name.strip_prefix("git:github.com/")) {
        return Some(name.to_string());
    }
    let mut parts = item.path.as_deref()?.strip_prefix("/code/")?.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    // A clone keeps its worktrees beside it, as `name.branch`.
    Some(format!("{owner}/{}", name.split('.').next()?))
}

fn website(name: &str) -> String {
    format!("https://{}.example", name.rsplit('/').next().unwrap_or(name))
}

/// The logos of [`super::logo`] stand at the address of the website.
fn with_site(item: &mut Item, url: String, trusted: bool) {
    item.icon = Some(Icon::Url(format!("{url}/icon.svg")));
    item.site = Some(Site { url, trusted });
}

/// Something at this path on the disk.
fn on_disk(path: &str, kind: &str) -> Item {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut item = Item::new(ItemId::path(path), kind, name);
    item.path = Some(path.to_string());
    item.flags.insert(flag::LOCAL.to_string());
    item
}

/// The folder of an owner.
fn owner(name: &str) -> Item {
    on_disk(&format!("/code/{name}"), kind::GROUP)
}

/// A plain clone at `/code/owner/name`.
pub fn clone(full: &str) -> Item {
    let (owner, _) = full.split_once('/').expect("owner/name");
    Item {
        prefix: Some(format!("{owner}/")),
        parent: Some(self::owner(owner).id),
        same_as: vec![format!("git:github.com/{full}").into()],
        facts: values([("layout", "clone"), ("branch", "main")]),
        ..on_disk(&format!("/code/{full}"), kind::REPO)
    }
}

/// A worktree of the repo at `repo`.
pub fn worktree(repo: &str, path: &str, branch: &str, changed: i64, changes: u32) -> Item {
    let mut item = Item {
        parent: Some(ItemId::path(repo)),
        changed: Some(changed),
        facts: values([("branch", branch)]),
        ..on_disk(path, kind::WORKTREE)
    };
    if changes > 0 {
        item.flags.insert(flag::DIRTY.to_string());
        item.facts.insert("changes".to_string(), changes.to_string());
    }
    item
}

impl Repo {
    fn item(&self) -> Item {
        let mut item = clone(&self.name);
        if self.away {
            item.id = ItemId::new(format!("github:{}", self.name));
            (item.parent, item.path) = (None, None);
            item.flags = [flag::REMOTE.to_string()].into();
            item.facts.clear();
            item.tier = if self.tier == Tier::Here { Tier::Mine } else { self.tier };
        } else if !self.worktrees.is_empty() {
            item.facts = values([("layout", "bare")]);
            item.flags.insert(flag::HOLLOW.to_string());
        }
        match self.tier {
            Tier::Here => drop(item.flags.insert(flag::MINE.to_string())),
            Tier::Others => drop(item.flags.insert(flag::STARRED.to_string())),
            _ => {}
        }
        item.about = Some(self.about.clone());
        item.url = Some(format!("https://github.com/{}", self.name));
        item.changed = Some(NOW - (self.days * DAY) as i64);
        item.facts.extend(values([("lang", &self.lang), ("stars", &self.stars.to_string())]));
        item.tags.clone_from(&self.tags);
        if self.site {
            with_site(&mut item, website(&self.name), self.tier != Tier::Others);
        }
        item
    }

    /// The repo and its worktrees.
    fn items(&self) -> impl Iterator<Item = Item> + '_ {
        let repo = format!("/code/{}", self.name);
        let worktrees = self.worktrees.iter().map(move |(name, branch, hours, changes)| {
            worktree(&repo, &format!("{repo}/{name}"), branch, NOW - hours * 3600, *changes)
        });
        std::iter::once(self.item()).chain(worktrees)
    }
}

impl Made {
    pub fn load() -> Self {
        let file = toml::from_str::<File>(include_str!("projects.toml"));
        let File { repos, far, stories, usual } = file.expect("the demo projects are valid");
        let far = far.iter().map(Repo::item).collect();
        let made = Self { code: Shelf::default(), github: Shelf::default(), far, usual, stories };
        for mut item in Demo::default().items.into_iter().chain(repos.iter().flat_map(Repo::items))
        {
            // The addresses in `items.json` are real; these are not.
            if item.site.is_some() && item.icon.is_none() {
                let name = full_name(&item).unwrap_or_default();
                let site = made.stories.get(&name).and_then(|story| story.site.clone());
                with_site(&mut item, site.unwrap_or_else(|| website(&name)), true);
            }
            match (&item.path, &item.prefix) {
                (None, _) => made.github.put(item),
                (_, Some(_)) => made.put_repo(item),
                _ => made.code.put(item),
            }
        }
        made
    }

    /// Put a repo on the disk, in the folder of its owner.
    pub fn put_repo(&self, repo: Item) {
        let folder = owner(repo.prefix.as_deref().unwrap_or_default().trim_end_matches('/'));
        if self.code.get(&folder.id).is_none() {
            self.code.put(folder);
        }
        self.code.put(repo);
    }

    /// Every repo, wherever it is.
    pub fn repo(&self, name: &str) -> Option<Item> {
        let all = [self.code.items(), self.github.items(), self.far.clone()];
        let mut repos = all.into_iter().flatten().filter(|item| item.kind == kind::REPO);
        repos.find(|repo| full_name(repo).as_deref() == Some(name))
    }

    /// The story of a repo. One that has none gets the usual.
    pub fn story(&self, item: &Item) -> Story {
        let name = full_name(item).unwrap_or_default();
        let mut story = self.stories.get(&name).cloned().unwrap_or_default();
        if story.readme.is_empty() {
            let title = name.rsplit('/').next().unwrap_or(&name);
            let about = self.repo(&name).and_then(|repo| repo.about).unwrap_or_default();
            story.readme = format!(
                "# {title}\n\n{about}.\n\n## Start\n\n```sh\ngit clone https://github.com/{name}\n```\n\nSmall, quiet and done when it is done."
            );
        }
        if story.commits.is_empty() {
            let usual = &self.usual.commits;
            let start = name.len() % usual.len();
            story.commits = usual.iter().cycle().skip(start).take(4).cloned().collect();
        }
        story
    }
}
