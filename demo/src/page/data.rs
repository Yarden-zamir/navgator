//! The made-up projects as items, and what their previews tell.

use super::DAY;
use crate::{Demo, NOW};
use navgator_core::item::{flag, kind, Icon, Item, ItemId, Site, Tier};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct File {
    repos: Vec<Repo>,
    far: Vec<Repo>,
    stories: BTreeMap<String, Story>,
}

#[derive(Clone, Deserialize)]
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

pub struct Data {
    pub here: Vec<Item>,
    pub away: Vec<Item>,
    /// Only a live search finds these.
    pub far: Vec<Item>,
    stories: BTreeMap<String, Story>,
}

/// `owner/name` of a repo or of anything inside it.
pub fn full_name(item: &Item) -> Option<String> {
    let git = item.same_as.iter();
    let known = git
        .filter_map(|name| name.strip_prefix("git:github.com/"))
        .next();
    known.map(str::to_string).or_else(|| {
        let inside = item.path.as_deref()?.strip_prefix("/code/")?;
        let mut parts = inside.split('/');
        let (owner, name) = (parts.next()?, parts.next()?);
        // A clone keeps its worktrees beside it, as `name.branch`.
        let name = name.split('.').next()?;
        Some(format!("{owner}/{name}"))
    })
}

fn website(name: &str) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
    format!("https://{name}.example")
}

/// The logos of [`super::logo`] stand at the address of the website.
fn with_site(item: &mut Item, url: String, trusted: bool) {
    item.icon = Some(Icon::Url(format!("{url}/icon.svg")));
    item.site = Some(Site { url, trusted });
}

impl Repo {
    fn item(&self) -> Item {
        let (owner, name) = self.name.split_once('/').expect("owner/name");
        let path = format!("/code/{}", self.name);
        let id = if self.away {
            ItemId::new(format!("github:{}", self.name))
        } else {
            ItemId::path(&path)
        };
        let mut item = Item::new(id, kind::REPO, name);
        item.prefix = Some(format!("{owner}/"));
        item.about = Some(self.about.clone());
        item.url = Some(format!("https://github.com/{}", self.name));
        item.same_as = vec![format!("git:github.com/{}", self.name)];
        item.changed = Some(NOW - (self.days * DAY as f64) as i64);
        item.facts.insert("lang".to_string(), self.lang.clone());
        item.facts
            .insert("stars".to_string(), self.stars.to_string());
        item.tags.clone_from(&self.tags);
        let mine = self.tier == Tier::Here;
        if mine {
            item.flags.insert(flag::MINE.to_string());
        }
        if self.tier == Tier::Others {
            item.flags.insert(flag::STARRED.to_string());
        }
        if self.away {
            item.flags.insert(flag::REMOTE.to_string());
            item.tier = if mine { Tier::Mine } else { self.tier };
        } else {
            item.flags.insert(flag::LOCAL.to_string());
            item.parent = Some(ItemId::path(&format!("/code/{owner}")));
            item.path = Some(path);
            let layout = if self.worktrees.is_empty() {
                item.facts.insert("branch".to_string(), "main".to_string());
                "clone"
            } else {
                "bare"
            };
            item.facts.insert("layout".to_string(), layout.to_string());
        }
        if self.site {
            with_site(&mut item, website(name), self.tier != Tier::Others);
        }
        item
    }

    fn inside(&self) -> impl Iterator<Item = Item> + '_ {
        let repo = format!("/code/{}", self.name);
        self.worktrees
            .iter()
            .map(move |(name, branch, hours, changes)| {
                worktree(
                    &repo,
                    &format!("{repo}/{name}"),
                    branch,
                    NOW - hours * 3600,
                    *changes,
                )
            })
    }
}

/// A worktree of the repo at `repo`.
pub fn worktree(repo: &str, path: &str, branch: &str, changed: i64, changes: u32) -> Item {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut item = Item::new(ItemId::path(path), kind::WORKTREE, name);
    item.parent = Some(ItemId::path(repo));
    item.path = Some(path.to_string());
    item.changed = Some(changed);
    item.flags.insert(flag::LOCAL.to_string());
    item.facts.insert("branch".to_string(), branch.to_string());
    if changes > 0 {
        item.flags.insert(flag::DIRTY.to_string());
        item.facts
            .insert("changes".to_string(), changes.to_string());
    }
    item
}

/// The folder of an owner.
pub fn owner(name: &str) -> Item {
    let path = format!("/code/{name}");
    let mut item = Item::new(ItemId::path(&path), kind::GROUP, name);
    item.path = Some(path);
    item.flags.insert(flag::LOCAL.to_string());
    item
}

impl Data {
    pub fn load() -> Self {
        let file: File =
            toml::from_str(include_str!("projects.toml")).expect("the demo projects are valid");
        let mut data = Self {
            here: Vec::new(),
            away: Vec::new(),
            far: file.far.iter().map(Repo::item).collect(),
            stories: file.stories,
        };
        let base = Demo::default().items.into_iter();
        let more = file
            .repos
            .iter()
            .flat_map(|repo| std::iter::once(repo.item()).chain(repo.inside()));
        for mut item in base.chain(more) {
            // The addresses in `items.json` are real; these are not.
            if item.site.is_some() && item.icon.is_none() {
                let name = full_name(&item).unwrap_or_default();
                let site = data.stories.get(&name).and_then(|story| story.site.clone());
                with_site(&mut item, site.unwrap_or_else(|| website(&name)), true);
            }
            match item.path {
                Some(_) => data.here.push(item),
                None => data.away.push(item),
            }
        }
        let known = |data: &Self, id: &ItemId| data.here.iter().any(|item| item.id == *id);
        let parents = data.here.iter().filter_map(|item| item.prefix.clone());
        for name in parents.collect::<std::collections::BTreeSet<_>>() {
            let owner = owner(name.trim_end_matches('/'));
            if !known(&data, &owner.id) {
                data.here.push(owner);
            }
        }
        data
    }

    /// The story of a repo. One that has none gets the usual.
    pub fn story(&self, item: &Item) -> Story {
        let name = full_name(item).unwrap_or_default();
        let mut story = self.stories.get(&name).cloned().unwrap_or_default();
        let title = name.rsplit('/').next().unwrap_or(&name);
        if story.readme.is_empty() {
            let all = [&self.here, &self.away, &self.far];
            let repo = all.into_iter().flatten().find(|one| {
                one.kind == kind::REPO && full_name(one).as_deref() == Some(name.as_str())
            });
            let about = repo.and_then(|repo| repo.about.clone()).unwrap_or_default();
            story.readme = format!(
                "# {title}\n\n{about}.\n\n## Start\n\n```sh\ngit clone https://github.com/{name}\n```\n\nSmall, quiet and done when it is done."
            );
        }
        if story.commits.is_empty() {
            let usual = [
                "Say what went wrong",
                "Fewer settings",
                "fix: an empty list is a list",
                "Update the README",
                "Start faster",
                "Remove what nobody used",
            ];
            let first = name.len() % usual.len();
            let rest = usual.iter().cycle().skip(first).take(4);
            story.commits = rest.map(ToString::to_string).collect();
        }
        story
    }
}
