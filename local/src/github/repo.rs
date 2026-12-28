//! Repos and accounts of GitHub, and the items that they become.

use super::said::Said;
use crate::web::address;
use navgator_core::item::{flag, kind, Icon, Item, ItemId, Site, Tier};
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
        same_as: vec![format!("git:github.com/{full}").to_lowercase()],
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn me() -> Me {
        Me {
            login: "Ada".to_string(),
            organizations: vec![Owner {
                login: "ferry".to_string(),
                name: Some("Ferry Lines".to_string()),
                creates: true,
            }],
        }
    }

    pub fn node(owner: &str, name: &str, pushed: &str) -> Value {
        json!({
            "name": name, "description": " Tide charts ", "homepageUrl": "tides.example.com",
            "pushedAt": pushed, "createdAt": "2025-01-01T00:00:00Z", "isFork": false,
            "isArchived": false, "isPrivate": true, "isTemplate": false,
            "viewerHasStarred": true, "stargazerCount": 12, "primaryLanguage": {"name": "Rust"},
            "owner": {"login": owner, "avatarUrl": "https://avatars.example.com/7?s=64"}
        })
    }

    #[test]
    fn a_repo_becomes_an_item() {
        let repo = Repo::read(&node("Ada", "Tidepool", "2026-12-20T10:00:00Z")).expect("a repo");
        let item = repo.item(&me(), false);
        assert_eq!(item.id.as_str(), "github:ada/tidepool");
        assert_eq!(item.parent, Some(id("ada")));
        assert_eq!(item.prefix.as_deref(), Some("Ada/"));
        assert_eq!(item.same_as, ["git:github.com/ada/tidepool"]);
        assert_eq!(item.about.as_deref(), Some("Tide charts"));
        let site = item.site.expect("a website");
        assert_eq!(site.url, "https://tides.example.com");
        assert!(site.trusted);
        assert_eq!(item.tier, Tier::Mine);
        let flags = item.flags.iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(flags, ["mine", "private", "remote", "starred"]);
        assert_eq!((&*item.facts["lang"], &*item.facts["stars"]), ("Rust", "12"));
        assert_eq!(item.changed, json!("2026-12-20T10:00:00Z").time());

        // An empty repo has no language, no push and no texts.
        let bare = json!({"name": "new", "owner": {"login": "ferry"}, "description": null});
        assert!(Repo::read(&bare).is_some());
        assert!(Repo::read(&json!({"name": "no owner"})).is_none());
    }

    #[test]
    fn only_the_users_own_websites_are_trusted() {
        let trusted = |change: &dyn Fn(&mut Repo)| {
            let node = node("Ada", "tidepool", "2026-12-20T10:00:00Z");
            let mut repo = Repo::read(&node).expect("a repo");
            change(&mut repo);
            let item = repo.item(&me(), false);
            item.site.expect("a website").trusted
        };
        assert!(trusted(&|_| ()));
        assert!(!trusted(&|repo| repo.fork = true));
        assert!(!trusted(&|repo| repo.owner = "ferry".to_string()));
    }

    #[test]
    fn a_fork_without_work_is_untouched() {
        let mut fork = Repo::read(&node("Ada", "reef", "2024-06-01T00:00:00Z")).expect("a repo");
        fork.fork = true;
        let untouched = |repo: &Repo| repo.item(&me(), false).is(flag::UNTOUCHED);
        assert!(untouched(&fork));
        fork.pushed = json!("2025-02-01T00:00:00Z").time();
        assert!(!untouched(&fork));
    }

    #[test]
    fn near_things_have_a_lower_tier() {
        let tier = |owner: &str, contributed: bool| {
            let node = node(owner, "reef", "2026-12-20T10:00:00Z");
            let repo = Repo::read(&node).expect("a repo");
            repo.item(&me(), contributed).tier
        };
        assert_eq!(tier("ada", false), Tier::Mine);
        assert_eq!(tier("Ferry", false), Tier::Ours);
        assert_eq!(tier("lantern", true), Tier::Ours);
        assert_eq!(tier("lantern", false), Tier::Others);
    }

    #[test]
    fn a_clone_and_a_worktree_know_their_repo() {
        let spot = |kind: &str, url: Option<&str>, same: &[&str]| {
            let mut item = Item::new(ItemId::path("/x"), kind, "x");
            item.url = url.map(str::to_string);
            item.same_as = same.iter().map(|name| name.to_string()).collect();
            Spot::of(&item)
        };
        let repo = Some(Spot::Repo("acorn/tidepool".to_string()));
        let tree = Some("https://github.com/acorn/tidepool/tree/feat/x");
        assert_eq!(spot("repo", None, &["git:github.com/acorn/tidepool"]), repo);
        assert_eq!(spot("worktree", tree, &[]), repo);
        let unpushed = Some("https://github.com/acorn/tidepool");
        assert_eq!(spot("worktree", unpushed, &[]), repo);
        let owner = Some("https://github.com/acorn");
        let group = Some(Spot::Owner("acorn".to_string()));
        assert_eq!(spot("group", owner, &[]), group);
        assert_eq!(spot("folder", owner, &[]), None);
        assert_eq!(spot("repo", Some("https://gitlab.com/a/b"), &[]), None);
    }
}
