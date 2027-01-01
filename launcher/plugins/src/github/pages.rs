//! The previews: the page of a repo or an owner, pull requests, issues and
//! checks.

mod checks;
mod numbered;
mod repo;

use super::{
    api::{Api, Fault, Kept, Why, YOUNG},
    lists::{self, Options},
    pulls,
    repo::{id, page, Repo, Spot, FIELDS},
    said::{ago, Said},
};
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Tone},
    item::Item,
    plugin::{Load, Out, Tab},
    problem::Problem,
    sync::Held,
};
use navgator_product::kind;
use serde_json::{json, Value};
use std::{path::Path, sync::Mutex, thread};

const PAGE: &str = "page";
const PULLS: &str = "pulls";
const ISSUES: &str = "issues";
const CHECKS: &str = "checks";

pub fn tabs(item: &Item) -> Vec<Tab> {
    let on_open = |id, title, icon, rank| Tab::new(id, title, icon).rank(rank).load(Load::OnOpen);
    let mut tabs = vec![Tab::new(PAGE, "GitHub", "\u{f408}").rank(20)];
    match Spot::of(item) {
        None => tabs.clear(),
        Some(Spot::Repo(_)) if matches!(item.kind.as_str(), pulls::PULL | pulls::ISSUE) => {
            tabs = vec![Tab::new(PAGE, "About", "\u{f408}").rank(20)];
            if item.fact("branch").is_some() {
                tabs.push(on_open(CHECKS, "Checks", "\u{f42e}", 13));
            }
        }
        Some(Spot::Owner(_)) => {}
        Some(Spot::Repo(_)) => tabs.extend([
            on_open(PULLS, "Pull requests", "\u{f407}", 15),
            on_open(ISSUES, "Issues", "\u{f41b}", 14),
            on_open(CHECKS, "Checks", "\u{f42e}", 13),
        ]),
    }
    tabs
}

pub fn preview(
    api: &Api,
    options: &Options,
    pictures: &Path,
    item: &Item,
    tab: &str,
    out: &Out<Doc>,
) -> Result<(), Fault> {
    let desk = Desk { api, out };
    let full = match Spot::of(item) {
        None => return Err(Problem::new("This is not on GitHub").into()),
        Some(Spot::Owner(owner)) => return desk.owner(options, &owner),
        Some(Spot::Repo(full)) => full,
    };
    // A repo stands for all of its branches.
    let one = matches!(item.kind.as_str(), kind::WORKTREE | kind::BRANCH);
    let branch = item.fact("branch").filter(|_| one);
    match tab {
        PULLS => desk.pulls(&full, branch),
        ISSUES => desk.issues(&full),
        CHECKS => desk.checks(&full, branch),
        _ => match item.fact("number").filter(|_| item.kind != kind::REPO) {
            Some(number) => desk.numbered(&full, number),
            None => desk.repo(&full, item, pictures),
        },
    }
}

/// A question whose answer is a part of a document.
struct Ask {
    title: String,
    /// The name of the kept answer. For REST, it is the path too.
    name: String,
    /// The question, its variables and the part that counts. None for REST.
    graph: Option<(String, Value, &'static str)>,
    /// When there is no such thing, that is an answer: `Null`.
    or_nothing: bool,
}

impl Ask {
    fn rest(title: String, path: String) -> Self {
        Self { title, name: path, graph: None, or_nothing: false }
    }

    fn or_nothing(self, or_nothing: bool) -> Self {
        Self { or_nothing, ..self }
    }

    fn put(&self, desk: &Desk) -> Result<Value, Fault> {
        let question = desk.api.about(&self.title, &desk.out.cancel);
        let answer = match &self.graph {
            None => question.get(&self.name),
            Some((query, variables, thing)) => {
                question.graph(query, variables.clone(), thing).inspect(|body| {
                    desk.api.keep(&self.name, &Kept::new(desk.api.now(), body));
                })
            }
        };
        match answer {
            Err(fault) if self.or_nothing && fault.why == Why::Missing => Ok(Value::Null),
            answer => answer,
        }
    }
}

struct Desk<'a> {
    api: &'a Api,
    out: &'a Out<Doc>,
}

impl Desk<'_> {
    /// Show what is known, ask again for what is not young, all at once, and
    /// show each answer that is news as soon as it is here. `doc` gets the
    /// answers in the order of `asks`, and gives none while too little is known.
    /// Says whether everything is new.
    fn show(
        &self,
        asks: &[Ask],
        doc: impl Fn(&[Option<Value>]) -> Option<Doc> + Sync,
    ) -> Result<bool, Fault> {
        let kept = asks.iter().map(|ask| self.api.kept::<Value>(&ask.name)).collect::<Vec<_>>();
        let is_due =
            |at: usize| !kept[at].as_ref().is_some_and(|kept| self.api.is_young(kept.at, YOUNG));
        let due = (0..asks.len()).filter(|at| is_due(*at)).collect::<Vec<_>>();
        let first = kept.first().and_then(|kept| Some(kept.as_ref()?.at));
        let answers = kept.into_iter().map(|kept| kept.map(|kept| kept.body)).collect::<Vec<_>>();
        let shown = doc(&answers);
        shown.iter().for_each(|doc| self.out.put(doc.clone()));

        let state = Mutex::new((answers, shown));
        let ask = |at: usize| -> Result<(), Fault> {
            let answer = asks[at].put(self)?;
            let (answers, shown) = &mut *state.held();
            answers[at] = Some(answer);
            let new = doc(answers);
            if let Some(new) = new.filter(|new| shown.as_ref() != Some(new)) {
                self.out.put(new.clone());
                *shown = Some(new);
            }
            Ok(())
        };
        let result = thread::scope(|scope| {
            let all = due.iter().map(|at| scope.spawn(|| ask(*at))).collect::<Vec<_>>();
            let ends = all.into_iter().map(|one| one.join().expect("the question does not panic"));
            // Wait for all of them, then the first that failed counts.
            ends.collect::<Vec<_>>().into_iter().collect::<Result<(), Fault>>()
        });
        let Err(fault) = result else { return Ok(true) };
        // What is known already is worth more than a problem that passes by
        // itself. It stays, with a word about why it is not new.
        let passes = matches!(fault.why, Why::Later | Why::TooSlow);
        let shown = state.held().1.take();
        let Some(mut doc) = shown.filter(|_| passes) else { return Err(fault) };
        let age = first.map(|at| match ago(at, self.api.now()).as_str() {
            "now" => ". This is what it said just now.".to_string(),
            ago => format!(". This is from {ago} ago."),
        });
        let why = fault.problem.cause.unwrap_or_default();
        let after_title = usize::from(matches!(doc.blocks.first(), Some(Block::Title { .. })));
        doc.blocks.insert(after_title, Block::note(why + &age.unwrap_or_default()));
        self.out.put(doc);
        Ok(false)
    }

    /// The page of a user or an organization, with its latest repos.
    fn owner(&self, options: &Options, owner: &str) -> Result<(), Fault> {
        let query = format!(
            "query($owner:String!){{repositoryOwner(login:$owner){{login \
             ...on User{{name bio followers{{totalCount}}}} ...on Organization{{name description}} \
             repositories(first:15,ownerAffiliations:[OWNER],\
             orderBy:{{field:PUSHED_AT,direction:DESC}}){{totalCount nodes{{...R}}}}}}}} {FIELDS}"
        );
        let ask = Ask {
            title: format!("No page of {owner}"),
            name: format!("owner {}", id(owner)),
            graph: Some((query, json!({ "owner": owner }), "/repositoryOwner")),
            or_nothing: false,
        };
        let listed = lists::known_repos(self.api, options);
        let doc = |body: &Value| {
            let repos = &body["repositories"];
            let title = body["name"].text().or(body["login"].text()).unwrap_or(owner);
            let about = body["bio"].text().or(body["description"].text());
            let count = format!("{} repos", repos["totalCount"].count());
            let followers = body["followers"]["totalCount"].as_u64();
            let followers = followers.map(|count| format!("{count} followers"));
            let mut blocks = vec![Block::title(title)];
            blocks.extend(about.map(Block::note));
            blocks.push(Block::facts(
                std::iter::once(Fact::new("\u{f401}", count))
                    .chain(followers.map(|count| Fact::new("\u{f41e}", count))),
            ));
            let rows = repos["nodes"].list().iter().filter_map(Repo::read).map(|repo| {
                let time = repo.changed().map(|time| ago(time, self.api.now()));
                let about = join([repo.about.as_deref(), time.as_deref()]);
                // What the list does not have can still open its page.
                let link = match listed.contains_key(&repo.id()) {
                    true => Link::Item(repo.id()),
                    false => Link::Url(page(&repo.full())),
                };
                Row::new("\u{f401}", repo.name).about(about).to(link)
            });
            blocks.push(Block::rows("Latest", rows));
            Doc { blocks }
        };
        self.show(&[ask], |answers| answers[0].as_ref().map(doc)).map(drop)
    }
}

/// A GraphQL question about a repo, or about one branch of it.
fn about_repo(full: &str, tab: &str, query: &str, branch: Option<&str>) -> Ask {
    let (owner, name) = full.split_once('/').unwrap_or_default();
    let mut variables = json!({ "owner": owner, "name": name });
    if tab == PULLS {
        variables["branch"] = branch.unwrap_or_default().into();
        variables["one"] = branch.is_some().into();
    }
    Ask {
        title: format!("No {} of {full}", words(tab)),
        name: format!("{tab} {full} {}", branch.unwrap_or_default()),
        graph: Some((query.to_string(), variables, "/repository")),
        or_nothing: false,
    }
}

/// What a tab has, for a person.
fn words(tab: &str) -> &'static str {
    if tab == PULLS {
        "pull requests"
    } else {
        "issues"
    }
}

/// The parts that are there, with a dot between them.
fn join<'a>(parts: impl IntoIterator<Item = Option<&'a str>>) -> String {
    let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}

/// The way to what does not fit.
fn rest(total: u64, shown: usize, url: String) -> Option<Block> {
    let more = total.checked_sub(shown as u64).filter(|more| *more > 0)?;
    let row = Row::new("\u{f46c}", format!("{more} more on GitHub"));
    Some(Block::rows("", [row.tone(Tone::Quiet).to(Link::Url(url))]))
}

#[cfg(test)]
mod tests;
