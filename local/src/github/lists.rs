//! The repos of one `[[sources]]` entry, list by list and page by page.
//!
//! GitHub needs seconds for a page, so every page goes out at once, every list
//! that came to its end is kept, and one that stopped halfway goes on there.

use super::{
    api::{Api, Fault, Kept, Why},
    repo::{self, Me, Owner, Repo, Show, FIELDS},
};
use navgator_core::{
    item::{Item, ItemId},
    plugin::{Batch, Cancel, Scan, Sink},
    problem::Problem,
    query,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Mutex,
    thread,
};

/// The first page is small, so that something shows soon. GitHub needs one to
/// four seconds for 50 repos and little more for 100, but gives up on some.
const FIRST_PAGE: usize = 50;
const PAGE: usize = 100;
const SMALLEST_PAGE: usize = 12;
/// Lists at a time. More makes GitHub slow and angry.
const AT_ONCE: usize = 5;
/// The place in a half list is good for this long.
const HALF: i64 = 600;
/// An organization can have a thousand active repos. Between two full looks,
/// only new pushes and new stars are read. A full one also sees what was
/// renamed, archived, deleted or lost its star elsewhere.
const FULL: i64 = 86_400;
/// The clocks of GitHub and of this Mac can differ.
const OVERLAP: i64 = 300;

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub show: Vec<Show>,
    /// More accounts, such as the organization behind a tool.
    pub owners: Vec<String>,
    /// Accounts to leave out, such as an organization that needs a sign-in.
    pub skip: Vec<String>,
    /// How old the last push in a repo of an organization may be, or `all`.
    pub active: String,
    /// How often to ask GitHub.
    pub every: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            show: vec![
                Show::Mine,
                Show::Contributed,
                Show::Organizations,
                Show::Starred,
            ],
            owners: Vec::new(),
            skip: Vec::new(),
            active: "90d".to_string(),
            every: "15m".to_string(),
        }
    }
}

impl Options {
    pub fn read(scan: &Scan) -> Result<Self, Problem> {
        let wrong = |cause: String| {
            Problem::new(format!("The source {:?} has a wrong setting", scan.source)).because(cause)
        };
        let options = match &scan.options {
            Value::Null => Self::default(),
            options => serde_json::from_value::<Self>(options.clone())
                .map_err(|error| wrong(error.to_string()))?,
        };
        let age = |key: &str, text: &str| {
            query::seconds(text)
                .map(|_| ())
                .ok_or_else(|| wrong(format!("{key} = {text:?} is no time such as 90d, 2w or 1y")))
        };
        age("every", &options.every)?;
        if options.active != "all" {
            age("active", &options.active)?;
        }
        Ok(options)
    }

    fn every(&self) -> i64 {
        query::seconds(&self.every).unwrap_or(900)
    }

    pub fn skips(&self, owner: &str) -> bool {
        self.skip
            .iter()
            .any(|skip| skip.eq_ignore_ascii_case(owner))
    }

    pub fn schema() -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "show": {
                    "type": "array",
                    "uniqueItems": true,
                    "items": {"enum": ["mine", "contributed", "organizations", "starred"]},
                    "default": ["mine", "contributed", "organizations", "starred"],
                    "description": "Which repos to list"
                },
                "owners": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "More users or organizations"
                },
                "skip": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Users or organizations to leave out"
                },
                "active": {
                    "type": "string",
                    "default": "90d",
                    "description": "List a repo of an organization only after a push in this time, such as 90d or 1y, or all"
                },
                "every": {
                    "type": "string",
                    "default": "15m",
                    "description": "How often to ask GitHub, such as 15m or 1h"
                }
            }
        })
    }
}

/// One list of GitHub.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Mine,
    Contributed,
    Starred,
    Owner(String),
}

/// The start of a list that did not come to its end.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Half {
    after: Option<String>,
    repos: Vec<Repo>,
}

impl Part {
    fn all(me: &Me, options: &Options) -> Vec<Self> {
        let mut parts = Vec::new();
        for show in &options.show {
            match show {
                Show::Mine => parts.push(Self::Mine),
                Show::Contributed => parts.push(Self::Contributed),
                Show::Starred => parts.push(Self::Starred),
                Show::Organizations => {
                    let all = me.organizations.iter();
                    parts.extend(all.map(|owner| Self::Owner(owner.login.to_lowercase())));
                }
            }
        }
        let more = options.owners.iter();
        parts.extend(more.map(|owner| Self::Owner(owner.to_lowercase())));
        parts.retain(|part| !matches!(part, Self::Owner(owner) if options.skips(owner)));
        // The order of the user, but each list once.
        let mut seen = BTreeSet::new();
        parts.retain(|part| seen.insert(part.clone()));
        parts
    }

    fn why(&self) -> Show {
        match self {
            Self::Mine => Show::Mine,
            Self::Contributed => Show::Contributed,
            Self::Starred => Show::Starred,
            Self::Owner(_) => Show::Organizations,
        }
    }

    /// The name in the cache. Another account or another limit is another list.
    fn name(&self, me: &Me, options: &Options) -> String {
        let login = me.login.to_lowercase();
        match self {
            Self::Mine => format!("{login} mine"),
            Self::Contributed => format!("{login} contributed"),
            Self::Starred => format!("{login} starred"),
            Self::Owner(owner) => format!("{login} owner {owner} {}", options.active),
        }
    }

    fn title(&self) -> String {
        match self {
            Self::Mine => "No new list of your repos".to_string(),
            Self::Contributed => "No new list of the repos you contributed to".to_string(),
            Self::Starred => "No new list of your stars".to_string(),
            Self::Owner(owner) => format!("No new list of the repos of {owner}"),
        }
    }

    fn query(&self) -> String {
        const NEWEST: &str = "orderBy:{field:PUSHED_AT,direction:DESC}";
        let (root, list) = match self {
            Self::Mine => (
                "viewer",
                format!("repositories(ownerAffiliations:[OWNER],{NEWEST},"),
            ),
            Self::Contributed => (
                "viewer",
                format!("repositoriesContributedTo(contributionTypes:[COMMIT,PULL_REQUEST],includeUserRepositories:false,{NEWEST},"),
            ),
            Self::Starred => (
                "viewer",
                "starredRepositories(orderBy:{field:STARRED_AT,direction:DESC},".to_string(),
            ),
            Self::Owner(_) => (
                "repositoryOwner(login:$owner)",
                format!("repositories(ownerAffiliations:[OWNER],{NEWEST},"),
            ),
        };
        let owner = match self {
            Self::Owner(_) => ",$owner:String!",
            _ => "",
        };
        format!(
            "query($first:Int!,$after:String{owner}){{root:{root}{{list:{list}first:$first,\
             after:$after){{pageInfo{{hasNextPage endCursor}} nodes{{...R}}}}}}}} {FIELDS}"
        )
    }
}

/// Who the user is and in which organizations.
pub fn me(api: &Api, limit: i64, cancel: &Cancel) -> Result<Me, Fault> {
    const QUERY: &str = "{viewer{login organizations(first:100){nodes{\
        login name viewerCanCreateRepositories}}}}";
    if let Some(kept) = known_me(api).filter(|kept| api.is_young(kept.at, limit)) {
        return Ok(kept.body);
    }
    let title = "GitHub does not say who you are";
    let (data, fault) = api.graph(title, QUERY, Value::Null, cancel)?;
    let viewer = &data["viewer"];
    let Some(login) = viewer["login"].as_str() else {
        return Err(fault.unwrap_or_else(|| Fault {
            why: Why::Other,
            problem: Problem::new(title).try_again(),
        }));
    };
    let nodes = viewer["organizations"]["nodes"].as_array();
    let organizations = nodes.into_iter().flatten().filter_map(|node| {
        Some(Owner {
            login: node["login"].as_str()?.to_string(),
            name: node["name"].as_str().map(str::to_string),
            creates: node["viewerCanCreateRepositories"]
                .as_bool()
                .unwrap_or_default(),
        })
    });
    let me = Me {
        login: login.to_string(),
        organizations: organizations.collect(),
    };
    let kept = Kept {
        at: api.now(),
        etag: None,
        body: me.clone(),
    };
    api.keep("me", &kept);
    Ok(me)
}

pub fn known_me(api: &Api) -> Option<Kept<Me>> {
    api.kept("me")
}

type Lists = BTreeMap<Part, Kept<Vec<Repo>>>;

fn known_lists(api: &Api, me: &Me, options: &Options, parts: &[Part]) -> Lists {
    let kept = parts.iter().filter_map(|part| {
        let kept = api.kept(&part.name(me, options))?;
        Some((part.clone(), kept))
    });
    kept.collect()
}

/// Why each repo is in the lists.
fn reasons(lists: &Lists) -> HashMap<ItemId, BTreeSet<Show>> {
    let mut reasons = HashMap::<_, BTreeSet<_>>::new();
    for (part, kept) in lists {
        for repo in &kept.body {
            reasons.entry(repo.id()).or_default().insert(part.why());
        }
    }
    reasons
}

/// The items of these repos and of their owners. A repo has the same item
/// whichever list brings it.
fn items<'a>(me: &Me, lists: &Lists, repos: impl IntoIterator<Item = &'a Repo>) -> Vec<Item> {
    let reasons = reasons(lists);
    let mut items = BTreeMap::new();
    for repo in repos {
        let owner = repo::owner_id(&repo.owner);
        items.entry(owner).or_insert_with(|| repo.owner_item(me));
        let why = reasons.get(&repo.id()).cloned().unwrap_or_default();
        items.insert(repo.id(), repo.item(me, &why));
    }
    items.into_values().collect()
}

/// All of them. The latest answer about a repo wins.
fn all_items(me: &Me, lists: &Lists) -> Vec<Item> {
    let mut by_age = lists.values().collect::<Vec<_>>();
    by_age.sort_by_key(|kept| kept.at);
    items(me, lists, by_age.into_iter().flat_map(|kept| &kept.body))
}

/// Bring everything that the source shows.
pub fn list(api: &Api, options: &Options, sink: &Sink<Batch>) -> Result<(), Problem> {
    let cancel = &sink.cancel;
    let me = match me(api, options.every(), cancel) {
        Ok(me) => me,
        Err(fault) => return fault.end(),
    };
    let parts = Part::all(&me, options);
    let mut lists = known_lists(api, &me, options, &parts);
    let (fresh, due): (Vec<_>, Vec<_>) = parts.into_iter().partition(|part| {
        let kept = lists.get(part);
        kept.is_some_and(|kept| api.is_young(kept.at, options.every()))
    });
    let mut faults = Vec::new();
    if !due.is_empty() {
        let known = fresh.iter().flat_map(|part| &lists[part].body);
        sink.put(Batch::Put(items(&me, &lists, known)));
        let board = Mutex::new(lists);
        faults = fetch(api, &me, options, &due, &board, sink);
        lists = board.into_inner().expect("no thread panics with the lock");
    }
    if cancel.is_cancelled() {
        return Ok(());
    }
    sink.put(Batch::Put(all_items(&me, &lists)));
    if faults.is_empty() {
        sink.put(Batch::Complete);
        return Ok(());
    }
    Err(together(faults))
}

/// Several lists at a time. Each page goes out when it is here.
fn fetch(
    api: &Api,
    me: &Me,
    options: &Options,
    due: &[Part],
    board: &Mutex<Lists>,
    sink: &Sink<Batch>,
) -> Vec<Problem> {
    let next = Mutex::new(due.iter());
    let faults = Mutex::new(Vec::new());
    let work = || loop {
        let part = next.lock().expect("the lock is fine").next();
        let Some(part) = part else { return };
        let result = pages(api, me, options, part, &sink.cancel, |page| {
            let mut lists = board.lock().expect("the lock is fine");
            // What the old list knows more stays until the new one is complete.
            let have = lists.entry(part.clone()).or_default();
            let new = page.iter().map(Repo::id).collect::<BTreeSet<_>>();
            have.body.retain(|repo| !new.contains(&repo.id()));
            have.body.extend(page.iter().cloned());
            sink.put(Batch::Put(items(me, &lists, page)));
        });
        match result {
            Ok(kept) => {
                let mut lists = board.lock().expect("the lock is fine");
                lists.insert(part.clone(), kept);
            }
            Err(Fault {
                why: Why::Cancelled,
                ..
            }) => return,
            Err(fault) => faults.lock().expect("the lock is fine").push(fault.problem),
        }
    };
    thread::scope(|scope| {
        for _ in 0..due.len().min(AT_ONCE) {
            scope.spawn(work);
        }
    });
    faults.into_inner().expect("the lock is fine")
}

fn pages(
    api: &Api,
    me: &Me,
    options: &Options,
    part: &Part,
    cancel: &Cancel,
    mut page: impl FnMut(&[Repo]),
) -> Result<Kept<Vec<Repo>>, Fault> {
    let title = part.title();
    let query = part.query();
    let name = part.name(me, options);
    let half_name = format!("{name} half");
    let since = match part {
        Part::Owner(_) => query::seconds(&options.active).map(|age| api.now() - age),
        _ => None,
    };
    // The list of the last look, when only the news are missing.
    let full_name = format!("{name} full");
    let last = Some(part)
        .filter(|part| matches!(part, Part::Owner(_) | Part::Starred))
        .and_then(|_| api.kept::<()>(&full_name))
        .filter(|full| api.is_young(full.at, FULL))
        .and_then(|_| api.kept::<Vec<Repo>>(&name));
    let seen = last.as_ref().map(|last| last.at - OVERLAP);
    let started = api.now();
    let mut have = api
        .kept::<Half>(&half_name)
        .filter(|_| last.is_none())
        .filter(|kept| kept.body.after.is_some() && api.is_young(kept.at, HALF))
        .map(|kept| kept.body)
        .unwrap_or_default();
    if !have.repos.is_empty() {
        page(&have.repos);
    }
    let mut most = PAGE;
    loop {
        let first = match have.after {
            None => most.min(FIRST_PAGE),
            Some(_) => most,
        };
        let mut variables = json!({ "first": first, "after": have.after });
        if let Part::Owner(owner) = part {
            variables["owner"] = json!(owner);
        }
        let (data, fault) = match api.graph(&title, &query, variables, cancel) {
            Err(fault) if fault.why == Why::TooSlow && first / 2 >= SMALLEST_PAGE => {
                most = first / 2;
                continue;
            }
            answer => answer?,
        };
        let list = &data["root"]["list"];
        // Errors about single repos are fine: this login may not see them.
        let Some(nodes) = list["nodes"].as_array() else {
            return Err(fault.unwrap_or_else(|| Fault {
                why: Why::Missing,
                problem: Problem::new(&title).because("GitHub does not know this account"),
            }));
        };
        let repos = nodes.iter().filter_map(Repo::read).collect::<Vec<_>>();
        let old = |repo: &Repo| since.is_some_and(|since| repo.changed() < Some(since));
        // The newest come first, so an old one at the end ends the list. An
        // empty repo has no push, and its place says nothing.
        let known = |repo: &Repo| match (part, &last) {
            // The newest star comes first, whenever its last push was.
            (Part::Starred, Some(last)) => last.body.iter().any(|have| have.id() == repo.id()),
            _ => seen.is_some_and(|seen| repo.changed() < Some(seen)),
        };
        let ended = repos
            .last()
            .is_some_and(|repo| repo.pushed.is_some() && (old(repo) || known(repo)));
        let repos = repos.into_iter().filter(|repo| !old(repo));
        let repos = repos.collect::<Vec<_>>();
        page(&repos);
        have.repos.extend(repos);
        let info = &list["pageInfo"];
        let after = info["endCursor"].as_str().map(str::to_string);
        let more = info["hasNextPage"] == true && after.is_some() && after != have.after;
        have.after = after.filter(|_| more && !ended);
        if have.after.is_some() {
            if last.is_none() {
                let half = Kept {
                    at: api.now(),
                    etag: None,
                    body: have.clone(),
                };
                api.keep(&half_name, &half);
            }
            continue;
        }
        let mut repos = have.repos;
        match last {
            Some(last) => {
                let new = repos.iter().map(Repo::id).collect::<BTreeSet<_>>();
                let rest = last.body.into_iter();
                repos.extend(rest.filter(|repo| !old(repo) && !new.contains(&repo.id())));
            }
            None => {
                let full = Kept {
                    at: started,
                    etag: None,
                    body: (),
                };
                api.keep(&full_name, &full);
                api.keep(&half_name, &Kept::<Half>::default());
            }
        }
        // A push during the look must not fall between two looks.
        let kept = Kept {
            at: started,
            etag: None,
            body: repos,
        };
        api.keep(&name, &kept);
        return Ok(kept);
    }
}

/// One problem that speaks for all.
fn together(mut problems: Vec<Problem>) -> Problem {
    let count = problems.len();
    let again = problems.iter().any(|problem| problem.again);
    let mut first = problems.swap_remove(0);
    if count > 1 {
        let same = problems.iter().all(|problem| problem.cause == first.cause);
        if !same {
            first.cause = Some(first.to_string());
        }
        first.title = format!("{count} lists of GitHub did not come");
    }
    first.again = again;
    first
}

/// Look again at single repos, for example after a star. `changed` also holds
/// paths of other plugins.
pub fn look_again(
    api: &Api,
    options: &Options,
    changed: &[String],
    sink: &Sink<Batch>,
) -> Result<(), Problem> {
    const QUERY: &str = "query($owner:String!,$name:String!){\
        repository(owner:$owner,name:$name){...R}}";
    let names = changed.iter().filter_map(|id| id.strip_prefix("github:"));
    for (owner, name) in names.filter_map(|name| name.split_once('/')) {
        let me = match me(api, options.every(), &sink.cancel) {
            Ok(me) => me,
            Err(fault) => return fault.end(),
        };
        let title = format!("No news about {owner}/{name}");
        let query = format!("{QUERY} {FIELDS}");
        let variables = json!({ "owner": owner, "name": name });
        let answer = api.graph(&title, &query, variables, &sink.cancel);
        let repo = match answer {
            Ok((data, None)) => Repo::read(&data["repository"]),
            Ok((_, Some(fault))) | Err(fault) if fault.why == Why::Missing => None,
            Ok((_, Some(fault))) | Err(fault) => return fault.end(),
        };
        let parts = Part::all(&me, options);
        let mut lists = known_lists(api, &me, options, &parts);
        let id = repo::id(owner, name);
        for (part, kept) in &mut lists {
            let had = kept.body.iter().position(|repo| repo.id() == id);
            let belongs = repo.as_ref().is_some_and(|repo| match part {
                Part::Mine => me.is(&repo.owner),
                Part::Starred => repo.starred,
                Part::Contributed => had.is_some(),
                Part::Owner(owner) => owner.eq_ignore_ascii_case(&repo.owner),
            });
            if let Some(at) = had {
                kept.body.remove(at);
            }
            if let Some(repo) = repo.as_ref().filter(|_| belongs) {
                kept.body.insert(had.unwrap_or(0), repo.clone());
            }
            if had.is_some() || belongs {
                api.keep(&part.name(&me, options), kept);
            }
        }
        let listed = lists.values().flat_map(|kept| &kept.body);
        sink.put(match repo {
            Some(repo) if listed.into_iter().any(|have| have.id() == id) => {
                Batch::Put(items(&me, &lists, [&repo]))
            }
            _ => Batch::Gone(vec![id]),
        });
    }
    Ok(())
}

/// Every repo that some list of this account has, for suggestions and links.
pub fn known_repos(api: &Api, options: &Options) -> Vec<Repo> {
    let Some(me) = known_me(api) else {
        return Vec::new();
    };
    let parts = Part::all(&me.body, options);
    let lists = known_lists(api, &me.body, options, &parts);
    let mut repos = BTreeMap::new();
    for repo in lists.into_values().flat_map(|kept| kept.body) {
        repos.insert(repo.id(), repo);
    }
    repos.into_values().collect()
}

#[cfg(test)]
mod tests;
