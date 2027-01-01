//! The repos of one `[[sources]]` entry, list by list and page by page.
//!
//! GitHub needs seconds for a page, so every page goes out at once, every list
//! that came to its end is kept, and one that stopped halfway goes on there.

// spec: docs/specs/freshness.md

use super::{
    api::{Api, Fault, Kept, Why},
    pulls,
    repo::{self, Me, Owner, Repo, Show, FIELDS},
    said::Said,
};
use navgator_core::{
    item::{Item, ItemId},
    plugin::{Batch, Cancel, Out, Scan},
    problem::Problem,
    query,
    sync::Held,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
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

/// The settings show the texts.
#[derive(Clone, Debug, PartialEq, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    /// Which repos to list
    #[schemars(title = "Repos to list")]
    pub show: Vec<Show>,
    /// More users or organizations
    #[schemars(title = "More owners")]
    pub owners: Vec<String>,
    /// Users or organizations to leave out
    #[schemars(title = "Owners to leave out")]
    pub skip: Vec<String>,
    /// List a repo of an organization only after a push in this time (pushedAt), such as 90d or 1y, or all
    #[schemars(title = "Only repos with a push in this time")]
    pub active: String,
    /// How often to ask GitHub, such as 15m or 1h (GraphQL, counts against the rate limit of your account)
    #[schemars(title = "Look again after")]
    pub every: String,
    /// List your open pull requests, each with the branch that it is from
    #[schemars(title = "Your open pull requests")]
    pub pulls: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            show: vec![Show::Mine, Show::Contributed, Show::Organizations, Show::Starred],
            owners: Vec::new(),
            skip: Vec::new(),
            active: "90d".to_string(),
            every: "15m".to_string(),
            pulls: true,
        }
    }
}

impl Options {
    pub fn read(scan: &Scan) -> Result<Self, Problem> {
        let wrong = |cause: String| {
            Problem::new(format!("The source {:?} has a wrong setting", scan.source)).because(cause)
        };
        let options = serde_json::from_value::<Option<Self>>(scan.options.clone());
        let options = options.map_err(|error| wrong(error.to_string()))?.unwrap_or_default();
        for (key, text) in [("every", &options.every), ("active", &options.active)] {
            let is_all = key == "active" && text == "all";
            if query::seconds(text).is_none() && !is_all {
                let cause = format!("{key} = {text:?} is no time such as 90d, 2w or 1y");
                return Err(wrong(cause));
            }
        }
        Ok(options)
    }

    fn every(&self) -> i64 {
        query::seconds(&self.every).unwrap_or(900)
    }

    pub fn skips(&self, owner: &str) -> bool {
        self.skip.iter().any(|skip| skip.eq_ignore_ascii_case(owner))
    }

    pub fn schema() -> Value {
        let mut schema = json!(schemars::schema_for!(Self));
        schema["properties"]["show"]["uniqueItems"] = true.into();
        let all = [
            ("active", ["30d", "90d", "1y", "all"], ["A month", "3 months", "A year", "All"]),
            ("every", ["5m", "15m", "1h", "1d"], ["5 minutes", "15 minutes", "An hour", "A day"]),
        ];
        for (key, values, names) in all {
            schema["properties"][key]["enum"] = json!(values);
            schema["properties"][key]["names"] = json!(names);
        }
        schema
    }
}

/// One list of GitHub.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Part {
    show: Show,
    /// For `Show::Organizations`, whose repos.
    owner: Option<String>,
}

/// The start of a list that did not come to its end.
#[derive(Clone, Default, Serialize, Deserialize)]
struct Half {
    after: Option<String>,
    repos: Vec<Repo>,
}

impl Part {
    fn title(&self) -> String {
        let whose = match (self.show, &self.owner) {
            (Show::Contributed, _) => "the repos you contributed to",
            (Show::Starred, _) => "your stars",
            (_, Some(owner)) => &format!("the repos of {owner}"),
            _ => "your repos",
        };
        format!("No new list of {whose}")
    }

    fn query(&self) -> String {
        const PUSHED: &str = "orderBy:{field:PUSHED_AT,direction:DESC}";
        const STARRED: &str = "orderBy:{field:STARRED_AT,direction:DESC}";
        let list = match self.show {
            Show::Contributed => format!(
                "repositoriesContributedTo(contributionTypes:[COMMIT,PULL_REQUEST],\
                 includeUserRepositories:false,{PUSHED}"
            ),
            Show::Starred => format!("starredRepositories({STARRED}"),
            _ => format!("repositories(ownerAffiliations:[OWNER],{PUSHED}"),
        };
        let (variable, root) = match self.owner {
            Some(_) => (",$owner:String!", "repositoryOwner(login:$owner)"),
            None => ("", "viewer"),
        };
        format!(
            "query($first:Int!,$after:String{variable}){{root:{root}{{list:{list},first:$first,\
             after:$after){{pageInfo{{hasNextPage endCursor}} nodes{{...R}}}}}}}} {FIELDS}"
        )
    }
}

/// Who the user is and in which organizations.
pub fn me(api: &Api, limit: i64, cancel: &Cancel) -> Result<Me, Fault> {
    const QUERY: &str = "{viewer{login organizations(first:100){nodes{\
        login name viewerCanCreateRepositories}}}}";
    if let Some(me) = api.young(ME, limit) {
        return Ok(me);
    }
    let title = "GitHub does not say who you are";
    let viewer = api.about(title, cancel).graph_with(QUERY, Value::Null, "/viewer", "/login")?;
    let text = |value: &Value| value.text().map(str::to_string);
    let organizations = viewer["organizations"]["nodes"].list().iter().filter_map(|node| {
        Some(Owner {
            login: text(&node["login"])?,
            name: text(&node["name"]),
            creates: node["viewerCanCreateRepositories"] == true,
        })
    });
    let me = Me {
        login: text(&viewer["login"]).unwrap_or_default(),
        organizations: organizations.collect(),
    };
    api.keep(ME, &Kept::new(api.now(), me.clone()));
    Ok(me)
}

const ME: &str = "me";

pub fn known_me(api: &Api) -> Option<Me> {
    api.kept(ME).map(|kept| kept.body)
}

type Lists = BTreeMap<Part, Kept<Vec<Repo>>>;

/// The items of these repos and of their owners. A repo has the same item
/// whichever of the lists brings it.
fn items<'a>(me: &Me, lists: &Lists, repos: impl IntoIterator<Item = &'a Repo>) -> Vec<Item> {
    let contributed = lists.iter().filter(|(part, _)| part.show == Show::Contributed);
    let contributed = contributed.flat_map(|(_, kept)| ids(&kept.body)).collect::<HashSet<_>>();
    let mut items = BTreeMap::new();
    for repo in repos {
        let owner = repo.owner_item(me);
        items.insert(owner.id.clone(), owner);
        let id = repo.id();
        items.insert(id.clone(), repo.item(me, contributed.contains(&id)));
    }
    items.into_values().collect()
}

/// Of repos that are in no list.
pub fn found(me: &Me, repos: &[Repo]) -> Vec<Item> {
    items(me, &Lists::new(), repos)
}

fn ids(repos: &[Repo]) -> HashSet<ItemId> {
    repos.iter().map(Repo::id).collect()
}

/// One look at the lists of an account.
struct Look<'a> {
    api: &'a Api,
    options: &'a Options,
    me: Me,
    /// In the order of the user, each list once.
    parts: Vec<Part>,
}

impl<'a> Look<'a> {
    fn new(api: &'a Api, options: &'a Options, me: Me) -> Self {
        let owner =
            |login: &String| Part { show: Show::Organizations, owner: Some(login.to_lowercase()) };
        let mut parts = Vec::new();
        for show in &options.show {
            match show {
                Show::Organizations => {
                    parts.extend(me.organizations.iter().map(|one| owner(&one.login)));
                }
                show => parts.push(Part { show: *show, owner: None }),
            }
        }
        parts.extend(options.owners.iter().map(owner));
        let mut seen = BTreeSet::new();
        parts.retain(|part| {
            let skip = part.owner.as_ref().is_some_and(|owner| options.skips(owner));
            !skip && seen.insert(part.clone())
        });
        Self { api, options, me, parts }
    }

    /// The name in the cache. Another account or another limit is another list.
    fn name(&self, part: &Part) -> String {
        let login = self.me.login.to_lowercase();
        match (part.show, &part.owner) {
            (Show::Contributed, _) => format!("{login} contributed"),
            (Show::Starred, _) => format!("{login} starred"),
            (_, Some(owner)) => format!("{login} owner {owner} {}", self.options.active),
            _ => format!("{login} mine"),
        }
    }

    fn known(&self) -> Lists {
        let kept = |part: &Part| Some((part.clone(), self.api.kept(&self.name(part))?));
        self.parts.iter().filter_map(kept).collect()
    }

    /// Several lists at a time. Each page goes out when it is here.
    fn fetch(&self, due: &[&Part], board: &Mutex<Lists>, out: &Out<Batch>) -> Vec<Problem> {
        let next = Mutex::new(due.iter());
        let faults = Mutex::new(Vec::new());
        let work = || loop {
            let part = next.held().next();
            let Some(&part) = part else { return };
            let result = self.pages(part, &out.cancel, |page| {
                let mut lists = board.held();
                // What the old list knows more stays until the new one is complete.
                let have = &mut lists.entry(part.clone()).or_default().body;
                let new = ids(page);
                have.retain(|repo| !new.contains(&repo.id()));
                have.extend_from_slice(page);
                out.put(Batch::Put(items(&self.me, &lists, page)));
            });
            match result {
                Ok(kept) => drop(board.held().insert(part.clone(), kept)),
                Err(Fault { why: Why::Cancelled, .. }) => return,
                Err(fault) => faults.held().push(fault.problem),
            }
        };
        thread::scope(|scope| {
            for _ in 0..due.len().min(AT_ONCE) {
                scope.spawn(work);
            }
        });
        let faults = std::mem::take(&mut *faults.held());
        faults
    }

    /// A whole list. `page` gets each part of it as soon as it is here.
    fn pages(
        &self,
        part: &Part,
        cancel: &Cancel,
        mut page: impl FnMut(&[Repo]),
    ) -> Result<Kept<Vec<Repo>>, Fault> {
        let api = self.api;
        let (title, query) = (part.title(), part.query());
        let question = api.about(&title, cancel);
        let name = self.name(part);
        let (full_name, half_name) = (format!("{name} full"), format!("{name} half"));
        // A push during the look must not fall between two looks.
        let started = api.now();
        // The list of the last look, when only the news are missing.
        let last = match part.show {
            Show::Organizations | Show::Starred => {
                api.young::<()>(&full_name, FULL).and_then(|()| api.kept::<Vec<Repo>>(&name))
            }
            _ => None,
        };
        let mut have = match last {
            Some(_) => Half::default(),
            None => api.young::<Half>(&half_name, HALF).unwrap_or_default(),
        };
        if !have.repos.is_empty() {
            page(&have.repos);
        }

        let before = |repo: &Repo, time: Option<i64>| time.is_some() && repo.changed() < time;
        let active = part.owner.as_ref().and_then(|_| query::seconds(&self.options.active));
        let oldest = active.map(|age| started - age);
        let is_old = |repo: &Repo| before(repo, oldest);
        let is_known = |repo: &Repo| match (part.show, &last) {
            // The newest star comes first, whenever its last push was.
            (Show::Starred, Some(last)) => last.body.iter().any(|have| have.id() == repo.id()),
            (_, last) => before(repo, last.as_ref().map(|last| last.at - OVERLAP)),
        };
        let mut most = PAGE;
        loop {
            let first = if have.after.is_none() { most.min(FIRST_PAGE) } else { most };
            let mut variables = json!({ "first": first, "after": have.after });
            if let Some(owner) = &part.owner {
                variables["owner"] = owner.as_str().into();
            }
            // An answer without a list must not empty ours.
            let list = match question.graph_with(&query, variables, "/root/list", "/nodes") {
                Err(fault) if fault.why == Why::TooSlow && first / 2 >= SMALLEST_PAGE => {
                    most = first / 2;
                    continue;
                }
                answer => answer?,
            };
            let mut repos = list["nodes"].list().iter().filter_map(Repo::read).collect::<Vec<_>>();
            // The newest come first, so an old one at the end ends the list. An
            // empty repo has no push, and its place says nothing.
            let ended = repos
                .last()
                .is_some_and(|repo| repo.pushed.is_some() && (is_old(repo) || is_known(repo)));
            repos.retain(|repo| !is_old(repo));
            page(&repos);
            have.repos.extend(repos);
            let info = &list["pageInfo"];
            let after = info["endCursor"].text().map(str::to_string);
            if ended || info["hasNextPage"] != true || after.is_none() || after == have.after {
                break;
            }
            have.after = after;
            if last.is_none() {
                api.keep(&half_name, &Kept::new(api.now(), have.clone()));
            }
        }

        let mut repos = have.repos;
        if let Some(last) = &last {
            let new = ids(&repos);
            let rest = last.body.iter().filter(|repo| !is_old(repo) && !new.contains(&repo.id()));
            repos.extend(rest.cloned());
        } else {
            api.keep(&full_name, &Kept::new(started, ()));
            api.keep(&half_name, &Kept::<Half>::default());
        }
        let kept = Kept::new(started, repos);
        api.keep(&name, &kept);
        Ok(kept)
    }
}

/// Bring everything that the source shows.
pub fn list(api: &Api, options: &Options, out: &Out<Batch>) -> Result<(), Fault> {
    let look = Look::new(api, options, me(api, options.every(), &out.cancel)?);
    let lists = look.known();
    let is_fresh =
        |part: &&Part| lists.get(part).is_some_and(|kept| api.is_young(kept.at, options.every()));
    let (fresh, due) = look.parts.iter().partition::<Vec<_>, _>(is_fresh);
    if !due.is_empty() {
        let known = fresh.iter().flat_map(|part| &lists[part].body);
        out.put(Batch::Put(items(&look.me, &lists, known)));
        if options.pulls {
            out.put(Batch::Put(pulls::known(api)));
        }
    }
    let lists = Mutex::new(lists);
    let mut faults = look.fetch(&due, &lists, out);
    // Without the lists, this would only fail in the same way.
    if options.pulls && faults.is_empty() && !out.cancel.is_cancelled() {
        match pulls::mine(api, &out.cancel) {
            Ok(all) => out.put(Batch::Put(all)),
            Err(fault) => faults.extend(fault.end().err()),
        }
    }
    if out.cancel.is_cancelled() {
        return Ok(());
    }
    // All of them. The latest answer about a repo wins.
    let lists = lists.held();
    let mut by_age = lists.values().collect::<Vec<_>>();
    by_age.sort_by_key(|kept| kept.at);
    let all = by_age.into_iter().flat_map(|kept| &kept.body);
    out.put(Batch::Put(items(&look.me, &lists, all)));
    match together(faults) {
        Some(problem) => Err(problem.into()),
        None => {
            out.put(Batch::Complete);
            Ok(())
        }
    }
}

/// One problem that speaks for all.
fn together(problems: Vec<Problem>) -> Option<Problem> {
    let mut first = problems.first()?.clone();
    if problems.len() > 1 {
        if problems.iter().any(|problem| problem.cause != first.cause) {
            first.cause = Some(first.to_string());
        }
        first.title = format!("{} lists of GitHub did not come", problems.len());
        first.again = problems.iter().any(|problem| problem.again);
    }
    Some(first)
}

/// Look again at single repos, for example after a star. `changed` also holds
/// paths of other plugins.
pub fn look_again(
    api: &Api,
    options: &Options,
    changed: &[String],
    out: &Out<Batch>,
) -> Result<(), Fault> {
    const QUERY: &str = "query($owner:String!,$name:String!){\
        repository(owner:$owner,name:$name){...R}}";
    let names = changed.iter().filter_map(|id| id.strip_prefix("github:"));
    for (owner, name) in names.filter_map(|full| full.split_once('/')) {
        let look = Look::new(api, options, me(api, options.every(), &out.cancel)?);
        let title = format!("No news about {owner}/{name}");
        let variables = json!({ "owner": owner, "name": name });
        let query = format!("{QUERY} {FIELDS}");
        let answer = api.about(&title, &out.cancel).graph(&query, variables, "/repository");
        let repo = match answer {
            Err(fault) if fault.why == Why::Missing => None,
            answer => Repo::read(&answer?),
        };
        let id = repo::id(&format!("{owner}/{name}"));
        let mut lists = look.known();
        let mut listed = false;
        for (part, kept) in &mut lists {
            let had = kept.body.iter().position(|repo| repo.id() == id);
            if let Some(at) = had {
                kept.body.remove(at);
            }
            let here = repo.as_ref().filter(|repo| match (part.show, &part.owner) {
                (Show::Starred, _) => repo.starred,
                (Show::Contributed, _) => had.is_some(),
                (_, Some(owner)) => owner.eq_ignore_ascii_case(&repo.owner),
                _ => look.me.is(&repo.owner),
            });
            if let Some(repo) = here {
                kept.body.insert(had.unwrap_or(0), repo.clone());
                listed = true;
            }
            if had.is_some() || here.is_some() {
                api.keep(&look.name(part), kept);
            }
        }
        out.put(match &repo {
            Some(repo) if listed => Batch::Put(items(&look.me, &lists, [repo])),
            _ => Batch::Gone(vec![id]),
        });
    }
    Ok(())
}

/// Every repo that some list of this account has, for suggestions and links.
pub fn known_repos(api: &Api, options: &Options) -> BTreeMap<ItemId, Repo> {
    let lists = known_me(api).map(|me| Look::new(api, options, me).known());
    let repos = lists.into_iter().flat_map(Lists::into_values).flat_map(|kept| kept.body);
    repos.map(|repo| (repo.id(), repo)).collect()
}

#[cfg(test)]
mod tests;
