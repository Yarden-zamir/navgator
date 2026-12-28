//! The previews: the page of a repo, its pull requests, issues and checks.

mod checks;
mod owner;

use super::{
    api::{Api, Fault, Kept, Why},
    lists::{self, Options},
    readme::{encode, Readme},
    repo::Spot,
    time,
};
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Tone},
    item::{flag, kind, Icon, Item},
    plugin::{Load, Sink, Tab},
    problem::Problem,
};
use serde_json::{json, Value};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
};

const PAGE: &str = "page";
const PULLS: &str = "pulls";
const ISSUES: &str = "issues";
const CHECKS: &str = "checks";
/// A list answer this young is not asked for again.
const YOUNG: i64 = 60;
/// Pictures of a private README are looked at again after a day.
const DAY: i64 = 86_400;
const MOST_PICTURES: usize = 24;

pub fn tabs(item: &Item) -> Vec<Tab> {
    let tab = |id: &str, title: &str, icon: &str, rank, load| Tab {
        id: id.to_string(),
        title: title.to_string(),
        icon: Some(Icon::Glyph(icon.to_string())),
        rank,
        load,
        ..Tab::default()
    };
    let page = tab(PAGE, "GitHub", "\u{f408}", 20, Load::Auto);
    match Spot::of(item) {
        None => Vec::new(),
        Some(Spot::Owner(_)) => vec![page],
        Some(Spot::Repo { .. }) => vec![
            page,
            tab(PULLS, "Pull requests", "\u{f407}", 15, Load::OnOpen),
            tab(ISSUES, "Issues", "\u{f41b}", 14, Load::OnOpen),
            tab(CHECKS, "Checks", "\u{f42e}", 13, Load::OnOpen),
        ],
    }
}

pub fn preview(
    api: &Api,
    options: &Options,
    pictures: &Path,
    item: &Item,
    tab: &str,
    sink: &Sink<Doc>,
) -> Result<(), Problem> {
    let result = match (Spot::of(item), tab) {
        (Some(Spot::Owner(owner)), _) => owner::owner_page(api, options, &owner, sink),
        (Some(Spot::Repo { owner, name }), tab) => {
            let of = Of {
                api,
                owner,
                name,
                branch: branch(item),
            };
            match tab {
                PULLS => of.pulls(sink),
                ISSUES => of.issues(sink),
                CHECKS => of.checks(sink),
                _ => of.page(item, pictures, sink),
            }
        }
        (None, _) => return Err(Problem::new("This is not on GitHub")),
    };
    result.or_else(Fault::end)
}

/// The branch that the item stands for. A repo stands for all of them.
fn branch(item: &Item) -> Option<String> {
    let one = matches!(item.kind.as_str(), kind::WORKTREE | kind::BRANCH);
    item.facts.get("branch").filter(|_| one).cloned()
}

fn row(icon: &str, tone: Tone, text: String, about: String, url: Option<&str>) -> Row {
    Row {
        icon: Some(Icon::Glyph(icon.to_string())),
        text,
        about: Some(about).filter(|about| !about.is_empty()),
        tone,
        to: url.map(|url| Link::Url(url.to_string())),
    }
}

fn fact(icon: &str, text: impl Into<String>) -> Fact {
    Fact {
        icon: Some(Icon::Glyph(icon.to_string())),
        text: text.into(),
    }
}

fn note(text: &str) -> Block {
    Block::Note {
        text: text.to_string(),
    }
}

/// The parts that are there, with a dot between them.
fn join<'a>(parts: impl IntoIterator<Item = Option<&'a str>>) -> String {
    let parts = parts.into_iter().flatten().filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(" · ")
}

/// What is known already is worth more than a problem that passes by itself. It
/// stays, with a word about why it is not new. `at` is when GitHub said it.
fn still(
    api: &Api,
    fault: Fault,
    known: Option<(Doc, Option<i64>)>,
    sink: &Sink<Doc>,
) -> Result<(), Fault> {
    let passes = matches!(fault.why, Why::Later | Why::TooSlow);
    let Some((mut doc, at)) = known.filter(|_| passes) else {
        return Err(fault);
    };
    let why = fault.problem.cause.unwrap_or_default();
    let age = at.map(|at| match time::ago(at, api.now()).as_str() {
        "now" => ". This is what it said just now.".to_string(),
        ago => format!(". This is from {ago} ago."),
    });
    let text = format!("{why}{}", age.unwrap_or_default());
    let title = matches!(doc.blocks.first(), Some(Block::Title { .. }));
    doc.blocks.insert(usize::from(title), Block::Note { text });
    sink.put(doc);
    Ok(())
}

/// A GraphQL question whose answer is one document.
struct Question<'a> {
    title: &'a str,
    /// The name of the kept answer.
    name: &'a str,
    query: &'a str,
    variables: Value,
    /// The part of the answer that counts.
    root: &'a str,
}

impl Question<'_> {
    /// Show the kept answer, then ask again unless it is young.
    fn show(self, api: &Api, sink: &Sink<Doc>, doc: impl Fn(&Value) -> Doc) -> Result<(), Fault> {
        let kept = api.kept::<Value>(self.name);
        if let Some(kept) = &kept {
            sink.put(doc(&kept.body));
            if api.is_young(kept.at, YOUNG) {
                return Ok(());
            }
        }
        let answer = api.graph(self.title, self.query, self.variables, &sink.cancel);
        let (mut data, fault) = match answer {
            Ok(answer) => answer,
            Err(fault) => {
                let known = kept.map(|kept| (doc(&kept.body), Some(kept.at)));
                return still(api, fault, known, sink);
            }
        };
        let body = data[self.root].take();
        if body.is_null() {
            return Err(fault.unwrap_or_else(|| Fault {
                why: Why::Missing,
                problem: Problem::new(self.title).because("GitHub does not know it"),
            }));
        }
        if kept.is_none_or(|kept| kept.body != body) {
            sink.put(doc(&body));
        }
        let at = api.now();
        api.keep(
            self.name,
            &Kept {
                at,
                etag: None,
                body,
            },
        );
        Ok(())
    }
}

struct Of<'a> {
    api: &'a Api,
    owner: String,
    name: String,
    branch: Option<String>,
}

impl Of<'_> {
    fn full(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }

    fn url(&self, rest: &str) -> String {
        format!("https://github.com/{}/{}{rest}", self.owner, self.name)
    }

    // ---------------------------------------------------------- the page

    fn page(&self, item: &Item, pictures: &Path, sink: &Sink<Doc>) -> Result<(), Fault> {
        struct State {
            repo: Value,
            /// `None` until we know; `Null` when there is no README.
            readme: Option<Value>,
        }
        let repo_path = format!("repos/{}", self.full().to_lowercase());
        let readme_path = format!("{repo_path}/readme");
        let known = [&repo_path, &readme_path].map(|path| self.api.known(path));
        let young = known
            .each_ref()
            .map(|known| matches!(known, Some((_, true))));
        let [repo, readme] = known.map(|known| known.map(|(body, _)| body));
        let state = Mutex::new(State {
            repo: repo.unwrap_or_default(),
            readme,
        });
        let show = |state: &State| {
            sink.put(self.page_doc(item, &state.repo, state.readme.as_ref(), pictures));
        };
        show(&state.lock().expect("the lock is fine"));
        // Both at once. Each shows as soon as it is here, if it is news.
        let title = format!("No page of {}", self.full());
        let (repo, readme) = thread::scope(|scope| {
            let repo = scope.spawn(|| {
                if young[0] {
                    return Ok(());
                }
                let body = self.api.ask(&title, &repo_path, &sink.cancel)?;
                let mut state = state.lock().expect("the lock is fine");
                if state.repo != body {
                    state.repo = body;
                    show(&state);
                }
                Ok(())
            });
            let readme = (|| {
                if young[1] {
                    return Ok(());
                }
                let title = format!("No README of {}", self.full());
                let body = match self.api.ask(&title, &readme_path, &sink.cancel) {
                    Err(fault) if fault.why == Why::Missing => Value::Null,
                    answer => answer?,
                };
                let mut state = state.lock().expect("the lock is fine");
                if state.readme.as_ref() != Some(&body) {
                    state.readme = Some(body);
                    show(&state);
                }
                Ok(())
            })();
            (repo.join().expect("the question does not panic"), readme)
        });
        let state = state.into_inner().expect("the lock is fine");
        if let Err(fault) = repo.and(readme) {
            // The list knows enough for a page, also when GitHub said nothing yet.
            let doc = self.page_doc(item, &state.repo, state.readme.as_ref(), pictures);
            let kept = self.api.kept::<Value>(&repo_path);
            return still(self.api, fault, Some((doc, kept.map(|kept| kept.at))), sink);
        }
        if state.repo["private"] == true {
            let readme = state.readme.as_ref().and_then(Readme::read);
            if readme.is_some_and(|readme| self.fetch(&readme, pictures, sink)) {
                show(&state);
            }
        }
        Ok(())
    }

    fn page_doc(&self, item: &Item, repo: &Value, readme: Option<&Value>, pictures: &Path) -> Doc {
        let text = |key: &str| repo[key].as_str().filter(|text| !text.is_empty());
        let mut blocks = vec![Block::Title { text: self.full() }];
        // Until GitHub answers, show what the list knows.
        let about = text("description").or(item.about.as_deref());
        blocks.extend(about.map(note));
        blocks.push(Block::Facts {
            facts: self.facts(item, repo),
        });
        let mut rows = Vec::new();
        if let Some(home) = text("homepage").and_then(crate::web::address::website) {
            let shown = crate::web::address::host(&home).to_string();
            let plain = Tone::Plain;
            rows.push(row("\u{f484}", plain, shown, String::new(), Some(&home)));
        }
        if let Some(parent) = repo["parent"]["full_name"].as_str() {
            let url = repo["parent"]["html_url"].as_str();
            let from = format!("Fork of {parent}");
            rows.push(row("\u{f402}", Tone::Plain, from, String::new(), url));
        }
        if !rows.is_empty() {
            blocks.push(Block::Rows { title: None, rows });
        }
        match readme {
            None => {}
            Some(Value::Null) => blocks.push(note("No README")),
            Some(answer) => blocks.push(match Readme::read(answer) {
                Some(readme) => {
                    let local = |path: &str| {
                        let file = self.picture(pictures, path);
                        file.is_file().then(|| file_url(&file))
                    };
                    Block::Markdown {
                        text: readme.complete(local),
                        base: Some(readme.page),
                        // What we got from GitHub, and nothing else of this disk.
                        pictures: Some(pictures.to_string_lossy().into_owned()),
                    }
                }
                None => note("The README is too large to show here"),
            }),
        }
        Doc { blocks }
    }

    fn facts(&self, item: &Item, repo: &Value) -> Vec<Fact> {
        let mut facts = Vec::new();
        let known = |key: &str| item.facts.get(key).map(String::as_str);
        let count = |key: &str| repo[key].as_u64();
        if let Some(lang) = repo["language"].as_str().or(known("lang")) {
            facts.push(fact("\u{f444}", lang));
        }
        let stars = count("stargazers_count").map(|count| count.to_string());
        if let Some(stars) = stars.as_deref().or(known("stars")) {
            facts.push(fact("\u{f41e}", stars));
        }
        for (key, icon) in [
            ("forks_count", "\u{f402}"),
            ("open_issues_count", "\u{f41b}"),
        ] {
            if let Some(count) = count(key).filter(|count| *count > 0) {
                facts.push(fact(icon, count.to_string()));
            }
        }
        if let Some(branch) = repo["default_branch"].as_str() {
            facts.push(fact("\u{f418}", branch));
        }
        let pushed = repo["pushed_at"].as_str().and_then(time::parse);
        if let Some(pushed) = pushed {
            facts.push(fact("\u{f43a}", time::ago(pushed, self.api.now())));
        }
        if let Some(license) = repo["license"]["spdx_id"].as_str() {
            if license != "NOASSERTION" {
                facts.push(fact("\u{f0e3}", license));
            }
        }
        for flag in [flag::PRIVATE, flag::ARCHIVED, flag::TEMPLATE] {
            let key = if flag == flag::TEMPLATE {
                "is_template"
            } else {
                flag
            };
            if repo[key].as_bool().unwrap_or_else(|| item.is(flag)) {
                facts.push(Fact {
                    icon: None,
                    text: flag.to_string(),
                });
            }
        }
        let topics = repo["topics"].as_array().into_iter().flatten();
        facts.extend(topics.filter_map(Value::as_str).map(|topic| Fact {
            icon: None,
            text: format!("#{topic}"),
        }));
        facts
    }

    /// Where a picture of a private repo is kept. Only `gh` may load it.
    fn picture(&self, folder: &Path, path: &str) -> PathBuf {
        let safe = |ch: char| {
            if ch.is_ascii_alphanumeric() || ch == '.' {
                ch
            } else {
                '-'
            }
        };
        let end = path.rsplit('/').next().unwrap_or(path);
        let end = end.chars().map(safe).collect::<String>();
        let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
        let repo = self.full().replace('/', "-").to_lowercase();
        folder.join(repo).join(format!("{hash:016x}-{end}"))
    }

    /// Get the pictures that are missing or old. A picture that does not come
    /// stays a broken picture, as on GitHub; the text is what counts.
    fn fetch(&self, readme: &Readme, folder: &Path, sink: &Sink<Doc>) -> bool {
        let old = |file: &Path| {
            let age = fs::metadata(file)
                .and_then(|data| data.modified())
                .ok()
                .and_then(|time| time.elapsed().ok());
            age.is_none_or(|age| age.as_secs() as i64 > DAY)
        };
        let due = readme.pictures().into_iter().take(MOST_PICTURES);
        let due = due.map(|path| (self.picture(folder, &path), path));
        let due = due.filter(|(file, _)| old(file)).collect::<Vec<_>>();
        let next = Mutex::new(due.iter());
        let news = Mutex::new(false);
        let work = || loop {
            let one = next.lock().expect("the lock is fine").next();
            let Some((file, path)) = one else { return };
            let ask = format!("repos/{}/contents/{}", self.full(), encode(path));
            let Ok(bytes) = self.api.bytes("No picture", &ask, &sink.cancel) else {
                continue;
            };
            if fs::read(file).is_ok_and(|have| have == bytes) {
                // The same picture, but young again.
                let _ = fs::File::open(file)
                    .and_then(|file| file.set_modified(std::time::SystemTime::now()));
            } else if save(file, &bytes).is_ok() {
                *news.lock().expect("the lock is fine") = true;
            }
        };
        thread::scope(|scope| {
            for _ in 0..due.len().min(4) {
                scope.spawn(work);
            }
        });
        news.into_inner().expect("the lock is fine")
    }

    // ------------------------------------------------------------- lists

    fn graph(
        &self,
        title: &str,
        key: &str,
        query: &str,
        sink: &Sink<Doc>,
        doc: impl Fn(&Value) -> Doc,
    ) -> Result<(), Fault> {
        let question = Question {
            title,
            name: &format!(
                "{key} {} {}",
                self.full(),
                self.branch.as_deref().unwrap_or("")
            ),
            query,
            variables: json!({
                "owner": self.owner,
                "name": self.name,
                "branch": self.branch.as_deref().unwrap_or_default(),
                "one": self.branch.is_some(),
            }),
            root: "repository",
        };
        question.show(self.api, sink, doc)
    }

    fn pulls(&self, sink: &Sink<Doc>) -> Result<(), Fault> {
        const QUERY: &str = "query($owner:String!,$name:String!,$branch:String!,$one:Boolean!){\
            repository(owner:$owner,name:$name){\
            here:pullRequests(headRefName:$branch,first:20,orderBy:{field:CREATED_AT,direction:DESC})\
            @include(if:$one){nodes{...P}}\
            open:pullRequests(states:OPEN,first:40,orderBy:{field:UPDATED_AT,direction:DESC}){\
            totalCount nodes{...P}}}}\
            fragment P on PullRequest{number title url state isDraft isCrossRepository viewerDidAuthor \
            updatedAt reviewDecision author{login} \
            commits(last:1){nodes{commit{statusCheckRollup{state}}}}}";
        let title = format!("No pull requests of {}", self.full());
        self.graph(&title, PULLS, QUERY, sink, |body| self.pulls_doc(body))
    }

    fn pulls_doc(&self, body: &Value) -> Doc {
        let list = |key: &str| body[key]["nodes"].as_array().cloned().unwrap_or_default();
        // The fork of a stranger can have a branch of the same name. The newest
        // one that is open says what happens now; closed ones are history.
        let mut here = list("here");
        here.retain(|pull| pull["isCrossRepository"] != true || pull["viewerDidAuthor"] == true);
        let open_one = here.iter().position(|pull| pull["state"] == "OPEN");
        here = here
            .into_iter()
            .skip(open_one.unwrap_or(0))
            .take(1)
            .collect();
        let is_here = |pull: &Value| here.iter().any(|have| have["number"] == pull["number"]);
        let open = list("open").into_iter().filter(|pull| !is_here(pull));
        let (yours, others): (Vec<_>, Vec<_>) =
            open.partition(|pull| pull["viewerDidAuthor"] == true);
        let total = body["open"]["totalCount"].as_u64().unwrap_or_default();
        let shown = body["open"]["nodes"].as_array().map_or(0, Vec::len) as u64;
        let mut blocks = Vec::new();
        if let (Some(branch), true) = (&self.branch, here.is_empty()) {
            blocks.push(note(&format!("No pull request for {branch}")));
        }
        for (title, pulls) in [("This branch", here), ("Yours", yours), ("Open", others)] {
            if !pulls.is_empty() {
                blocks.push(Block::Rows {
                    title: Some(title.to_string()),
                    rows: pulls.iter().map(|pull| self.pull(pull)).collect(),
                });
            }
        }
        if total == 0 {
            blocks.push(note("No open pull requests"));
        }
        blocks.extend(self.rest(total, shown, "/pulls"));
        Doc { blocks }
    }

    fn pull(&self, pull: &Value) -> Row {
        let (icon, state, tone) = match (pull["state"].as_str(), pull["isDraft"] == true) {
            (Some("MERGED"), _) => ("\u{f419}", "merged", Tone::Purple),
            (Some("CLOSED"), _) => ("\u{f407}", "closed", Tone::Bad),
            (_, true) => ("\u{f4dd}", "draft", Tone::Quiet),
            _ => ("\u{f407}", "", Tone::Good),
        };
        let commit = &pull["commits"]["nodes"][0]["commit"];
        let (checks, tone) = match commit["statusCheckRollup"]["state"].as_str() {
            Some("FAILURE" | "ERROR") => ("checks fail", Tone::Bad),
            Some("PENDING" | "EXPECTED") => ("checks run", Tone::Wait),
            _ => ("", tone),
        };
        let review = match pull["reviewDecision"].as_str() {
            Some("APPROVED") => "approved",
            Some("CHANGES_REQUESTED") => "changes requested",
            _ => "",
        };
        self.numbered(pull, icon, tone, [state, checks, review])
    }

    fn numbered(&self, node: &Value, icon: &str, tone: Tone, more: [&str; 3]) -> Row {
        let time = node["updatedAt"].as_str().and_then(time::parse);
        let time = time.map(|time| time::ago(time, self.api.now()));
        let author = node["author"]["login"].as_str();
        let about = join(more.into_iter().map(Some).chain([author, time.as_deref()]));
        let title = node["title"].as_str().unwrap_or_default();
        let text = format!("#{} {title}", node["number"]);
        row(icon, tone, text, about, node["url"].as_str())
    }

    /// The way to what does not fit.
    fn rest(&self, total: u64, shown: u64, page: &str) -> Option<Block> {
        let more = total.checked_sub(shown).filter(|more| *more > 0)?;
        let text = format!("{more} more on GitHub");
        let url = self.url(page);
        let rows = vec![row(
            "\u{f46c}",
            Tone::Quiet,
            text,
            String::new(),
            Some(&url),
        )];
        Some(Block::Rows { title: None, rows })
    }

    fn issues(&self, sink: &Sink<Doc>) -> Result<(), Fault> {
        const QUERY: &str = "query($owner:String!,$name:String!){\
            repository(owner:$owner,name:$name){hasIssuesEnabled \
            issues(states:OPEN,first:50,orderBy:{field:UPDATED_AT,direction:DESC}){totalCount \
            nodes{number title url updatedAt author{login} comments{totalCount} \
            labels(first:4){nodes{name}} assignees(first:5){nodes{login}}}}}}";
        let me = lists::known_me(self.api).map(|kept| kept.body.login);
        let title = format!("No issues of {}", self.full());
        self.graph(&title, ISSUES, QUERY, sink, |body| {
            self.issues_doc(body, me.as_deref())
        })
    }

    fn issues_doc(&self, body: &Value, me: Option<&str>) -> Doc {
        if body["hasIssuesEnabled"] == false {
            return Doc::of([note("This repo has no issues page")]);
        }
        let nodes = body["issues"]["nodes"].as_array();
        let nodes = nodes.map(Vec::as_slice).unwrap_or_default();
        let total = body["issues"]["totalCount"].as_u64().unwrap_or_default();
        let is_yours = |issue: &&Value| {
            let all = issue["assignees"]["nodes"].as_array().into_iter().flatten();
            me.is_some() && all.into_iter().any(|one| one["login"].as_str() == me)
        };
        let (yours, others): (Vec<_>, Vec<_>) = nodes.iter().partition(is_yours);
        let mut blocks = Vec::new();
        for (title, issues) in [("Yours", yours), ("Open", others)] {
            if !issues.is_empty() {
                let rows = issues.into_iter().map(|issue| {
                    let labels = issue["labels"]["nodes"].as_array().into_iter().flatten();
                    let labels = labels.filter_map(|label| label["name"].as_str());
                    let labels = labels.collect::<Vec<_>>().join(", ");
                    let talk = match issue["comments"]["totalCount"].as_u64() {
                        None | Some(0) => String::new(),
                        Some(1) => "1 comment".to_string(),
                        Some(count) => format!("{count} comments"),
                    };
                    self.numbered(issue, "\u{f41b}", Tone::Good, [&labels, &talk, ""])
                });
                blocks.push(Block::Rows {
                    title: Some(title.to_string()),
                    rows: rows.collect(),
                });
            }
        }
        if total == 0 {
            blocks.push(note("No open issues"));
        }
        blocks.extend(self.rest(total, nodes.len() as u64, "/issues"));
        Doc { blocks }
    }
}

fn file_url(file: &Path) -> String {
    format!("file://{}", encode(&file.to_string_lossy()))
}

fn save(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    // Another preview may write the same picture now.
    let id = format!("{:?}", thread::current().id());
    let id = id.replace(|ch: char| !ch.is_ascii_digit(), "");
    let new = file.with_extension(format!("{}-{id}.new", std::process::id()));
    fs::write(&new, bytes)?;
    fs::rename(&new, file)
}

#[cfg(test)]
mod tests;
