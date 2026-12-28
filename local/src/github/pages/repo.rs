//! The page of a repo with its README.

use super::*;
use crate::{
    files::paths,
    github::{
        api::hash,
        readme::{encode, Readme},
    },
    web::address,
};
use navgator_core::item::flag;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};

/// Pictures of a private README are looked at again after a day.
const DAY: Duration = Duration::from_secs(86_400);
const MOST_PICTURES: usize = 24;

impl Desk<'_> {
    pub fn repo(&self, full: &str, item: &Item, pictures: &Path) -> Result<(), Fault> {
        let path = format!("repos/{}", full.to_lowercase());
        let asks = [
            Ask::rest(format!("No page of {full}"), path.clone()),
            Ask::rest(format!("No README of {full}"), format!("{path}/readme")).or_nothing(true),
        ];
        let pictures = Pictures {
            path: &path,
            // Only `gh` may load those of a private repo.
            folder: &pictures.join(full.replace('/', "-").to_lowercase()),
            all: pictures,
        };
        // Until GitHub answers, show what the list knows.
        let doc = |answers: &[Option<Value>]| {
            let repo = answers[0].as_ref().unwrap_or(&Value::Null);
            let mut blocks = vec![Block::title(full)];
            blocks.extend(repo["description"].text().or(item.about.as_deref()).map(Block::note));
            blocks.push(Block::facts(self.facts(item, repo)));
            let rows = links(repo);
            if !rows.is_empty() {
                blocks.push(Block::rows("", rows));
            }
            blocks.extend(answers[1].as_ref().map(|readme| pictures.readme(readme)));
            Some(Doc { blocks })
        };
        if !self.show(&asks, doc)? {
            return Ok(());
        }
        let answers = asks.map(|ask| Some(self.api.kept::<Value>(&ask.name)?.body));
        if let [Some(repo), Some(readme)] = &answers {
            let readme = Readme::read(readme).filter(|_| repo["private"] == true);
            if readme.is_some_and(|readme| pictures.fetch(&readme, self)) {
                self.sink.put(doc(&answers).expect("there is always a page"));
            }
        }
        Ok(())
    }

    fn facts(&self, item: &Item, repo: &Value) -> Vec<Fact> {
        let some = |key: &str| Some(repo[key].count()).filter(|count| *count > 0);
        let text = |value: &str| value.to_string();
        let count = |count: u64| count.to_string();
        let stars = repo["stargazers_count"].as_u64().map(count);
        let license = repo["license"]["spdx_id"].text().filter(|id| *id != "NOASSERTION");
        let facts = [
            ("\u{f444}", repo["language"].text().or(item.fact("lang")).map(text)),
            ("\u{f41e}", stars.or(item.fact("stars").map(text))),
            ("\u{f402}", some("forks_count").map(count)),
            ("\u{f41b}", some("open_issues_count").map(count)),
            ("\u{f418}", repo["default_branch"].text().map(text)),
            ("\u{f43a}", repo["pushed_at"].time().map(|time| ago(time, self.api.now()))),
            ("\u{f0e3}", license.map(text)),
        ];
        let facts = facts.into_iter().filter_map(|(icon, text)| Some(Fact::new(icon, text?)));
        let flags = [
            ("private", flag::PRIVATE),
            ("archived", flag::ARCHIVED),
            ("is_template", flag::TEMPLATE),
        ];
        let flags = flags
            .into_iter()
            .filter(|(key, flag)| repo[*key].as_bool().unwrap_or_else(|| item.is(flag)));
        let flags = flags.map(|(_, flag)| Fact::new("", flag));
        let topics = repo["topics"].list().iter().filter_map(Value::as_str);
        let topics = topics.map(|topic| Fact::new("", format!("#{topic}")));
        facts.chain(flags).chain(topics).collect()
    }
}

/// Its website and the repo that it comes from.
fn links(repo: &Value) -> Vec<Row> {
    let mut rows = Vec::new();
    if let Some(home) = repo["homepage"].text().and_then(address::website) {
        rows.push(Row::new("\u{f484}", address::host(&home)).to(Link::url(&home)));
    }
    let parent = &repo["parent"];
    if let Some(name) = parent["full_name"].text() {
        let url = parent["html_url"].text().map(Link::url);
        rows.push(Row::new("\u{f402}", format!("Fork of {name}")).to(url));
    }
    rows
}

/// Those of a README that this disk has.
struct Pictures<'a> {
    /// Of the repo, for REST.
    path: &'a str,
    /// Of this repo.
    folder: &'a Path,
    /// Of all repos.
    all: &'a Path,
}

impl Pictures<'_> {
    /// `answer` is `Null` when there is no README.
    fn readme(&self, answer: &Value) -> Block {
        if answer.is_null() {
            return Block::note("No README");
        }
        let Some(readme) = Readme::read(answer) else {
            return Block::note("The README is too large to show here");
        };
        let local = |path: &str| {
            let file = self.file(path);
            file.is_file().then(|| format!("file://{}", encode(&file.to_string_lossy())))
        };
        Block::Markdown {
            text: readme.complete(local),
            base: Some(readme.page),
            // What we got from GitHub, and nothing else of this disk.
            pictures: Some(self.all.to_string_lossy().into_owned()),
        }
    }

    fn file(&self, path: &str) -> PathBuf {
        let end = path.rsplit('/').next().unwrap_or(path);
        let end = end.replace(|ch: char| !ch.is_ascii_alphanumeric() && ch != '.', "-");
        self.folder.join(format!("{:016x}-{end}", hash(path)))
    }

    /// Get the pictures that are missing or old. A picture that does not come
    /// stays a broken picture, as on GitHub; the text is what counts. Says
    /// whether there is a new one.
    fn fetch(&self, readme: &Readme, desk: &Desk) -> bool {
        let is_young = |file: &Path| {
            let changed = fs::metadata(file).and_then(|about| about.modified());
            changed.is_ok_and(|time| time.elapsed().is_ok_and(|age| age <= DAY))
        };
        let due = readme.pictures().into_iter().take(MOST_PICTURES);
        let due = due.map(|path| (self.file(&path), path));
        let next = Mutex::new(due.filter(|(file, _)| !is_young(file)));
        let news = Mutex::new(false);
        let work = || loop {
            let one = next.held().next();
            let Some((file, path)) = one else { return };
            let ask = format!("{}/contents/{}", self.path, encode(&path));
            let Ok(bytes) = desk.api.about("No picture", &desk.sink.cancel).bytes(&ask) else {
                continue;
            };
            if fs::read(&file).is_ok_and(|have| have == bytes) {
                // The same picture, but young again.
                let _ = fs::File::open(&file).and_then(|file| file.set_modified(SystemTime::now()));
            } else if paths::replace(&file, &bytes).is_ok() {
                *news.held() = true;
            }
        };
        thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(work);
            }
        });
        let news = *news.held();
        news
    }
}
