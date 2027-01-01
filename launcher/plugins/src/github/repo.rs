//! Repos and accounts of GitHub, and the items that they become.

use super::said::Said;
use crate::web::address;
use navgator_core::item::{Icon, Item, ItemId, Site, Tier};
use navgator_product::{flag, kind};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a question asks about each repo. `Repo::read` reads it.
pub const FIELDS: &str = "fragment R on Repository{\
name description homepageUrl pushedAt createdAt isFork isArchived isPrivate isTemplate \
viewerHasStarred stargazerCount primaryLanguage{name} owner{login avatarUrl(size:64)}}";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Repo {
    pub owner: String,
    pub name: String,
    pub about: Option<String>,
    pub home: Option<String>,
    pub avatar: Option<String>,
    pub lang: Option<String>,
    pub stars: u64,
    pub pushed: Option<i64>,
    pub created: Option<i64>,
    pub fork: bool,
    pub archived: bool,
    pub private: bool,
    pub template: bool,
    pub starred: bool,
}

/// The account of the user.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Me {
    pub login: String,
    pub organizations: Vec<Owner>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Owner {
    pub login: String,
    pub name: Option<String>,
    /// The user may make repos in it.
    pub creates: bool,
}

impl Me {
    pub fn is(&self, login: &str) -> bool {
        self.login.eq_ignore_ascii_case(login)
    }

    fn organization(&self, login: &str) -> Option<&Owner> {
        self.organizations.iter().find(|owner| owner.login.eq_ignore_ascii_case(login))
    }

    fn tier(&self, owner: &str) -> Tier {
        if self.is(owner) {
            Tier::Mine
        } else if self.organization(owner).is_some() {
            Tier::Ours
        } else {
            Tier::Others
        }
    }
}

/// Why a repo is in the list. The config uses the same words.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum Show {
    Mine,
    Contributed,
    Organizations,
    Starred,
}

impl Repo {
    pub fn read(node: &Value) -> Option<Self> {
        let text = |value: &Value| value.text().map(str::to_string);
        Some(Self {
            owner: text(&node["owner"]["login"])?,
            name: text(&node["name"])?,
            about: text(&node["description"]),
            home: text(&node["homepageUrl"]),
            avatar: text(&node["owner"]["avatarUrl"]),
            lang: text(&node["primaryLanguage"]["name"]),
            stars: node["stargazerCount"].count(),
            pushed: node["pushedAt"].time(),
            created: node["createdAt"].time(),
            fork: node["isFork"] == true,
            archived: node["isArchived"] == true,
            private: node["isPrivate"] == true,
            template: node["isTemplate"] == true,
            starred: node["viewerHasStarred"] == true,
        })
    }

    /// `owner/name`
    pub fn full(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    pub fn id(&self) -> ItemId {
        id(&self.full())
    }

    /// The last push, or the start of a repo that has none.
    pub fn changed(&self) -> Option<i64> {
        self.pushed.or(self.created)
    }

    /// `contributed`: the user has a commit or a pull request in it.
    pub fn item(&self, me: &Me, contributed: bool) -> Item {
        let mine = me.is(&self.owner);
        // A fork without work brings the pushes of the original.
        let untouched = self.fork && (self.pushed.is_none() || self.pushed <= self.created);
        let flags = [
            (true, flag::REMOTE),
            (mine, flag::MINE),
            (contributed, flag::CONTRIBUTED),
            (self.fork, flag::FORK),
            (untouched, flag::UNTOUCHED),
            (self.archived, flag::ARCHIVED),
            (self.private, flag::PRIVATE),
            (self.template, flag::TEMPLATE),
            (self.starred, flag::STARRED),
        ];
        let flags = flags.into_iter().filter(|(yes, _)| *yes);
        let mut item = Item {
            parent: Some(id(&self.owner)),
            prefix: Some(format!("{}/", self.owner)),
            about: self.about.clone(),
            icon: self.avatar.clone().map(Icon::Url),
            // A fork starts with the homepage of the original.
            site: self
                .home
                .as_deref()
                .and_then(address::website)
                .map(|url| Site { url, trusted: mine && !self.fork }),
            flags: flags.map(|(_, flag)| flag.to_string()).collect(),
            changed: self.changed(),
            created: self.created,
            tier: match me.tier(&self.owner) {
                Tier::Others if contributed => Tier::Ours,
                tier => tier,
            },
            ..item(&self.full(), kind::REPO, &self.name)
        };
        item.facts.insert("stars".to_string(), self.stars.to_string());
        if let Some(lang) = &self.lang {
            item.facts.insert("lang".to_string(), lang.clone());
        }
        item
    }

    /// The group item that holds the repos of this owner.
    pub fn owner_item(&self, me: &Me) -> Item {
        let name = me.organization(&self.owner).and_then(|owner| owner.name.clone());
        let mut item = Item {
            icon: self.avatar.clone().map(Icon::Url),
            about: name.filter(|name| !name.eq_ignore_ascii_case(&self.owner)),
            tier: me.tier(&self.owner),
            ..item(&self.owner, kind::GROUP, &self.owner)
        };
        item.flags.insert(flag::REMOTE.to_string());
        if me.is(&self.owner) {
            item.flags.insert(flag::MINE.to_string());
        }
        item
    }
}

/// `full` is `owner/name` or an owner.
fn item(full: &str, kind: &str, name: &str) -> Item {
    Item {
        url: Some(page(full)),
        same_as: vec![format!("git:github.com/{full}").to_lowercase().into()],
        ..Item::new(id(full), kind, name)
    }
}

/// GitHub does not care about the case of names, but it can change.
pub fn id(full: &str) -> ItemId {
    ItemId::new(format!("github:{full}").to_lowercase())
}

pub fn page(full: &str) -> String {
    format!("https://github.com/{full}")
}

/// Where an item is on GitHub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Spot {
    Owner(String),
    /// `owner/name`
    Repo(String),
}

impl Spot {
    /// From the address or the names of an item, whoever brought it.
    pub fn of(item: &Item) -> Option<Self> {
        let url = item
            .url
            .as_deref()
            .and_then(|url| url.split_once("://")?.1.strip_prefix("github.com/"));
        let same = item.same_as.iter().find_map(|name| name.strip_prefix("git:github.com/"));
        let path = url.or(same)?.split(['?', '#']).next()?;
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        let owner = parts.next()?;
        match parts.next() {
            Some(name) => Some(Self::Repo(format!("{owner}/{}", name.trim_end_matches(".git")))),
            None => (item.kind == kind::GROUP).then(|| Self::Owner(owner.to_string())),
        }
    }

    pub fn owner(&self) -> &str {
        match self {
            Self::Owner(owner) => owner,
            Self::Repo(full) => full.split('/').next().unwrap_or_default(),
        }
    }
}
