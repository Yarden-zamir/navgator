//! Changes, commits, branches and worktrees. What you create or remove here
//! is really gone or there, until the page loads again.

use super::{
    ago,
    data::{self, Made},
    dice,
    play::{End, Play},
};
use crate::NOW;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Span, Tone},
    item::{Item, ItemId},
    plugin::{typed, Action, Outcome, Outlook, Suggestion, Values},
    problem::Problem,
};
use navgator_product::{flag, git, kind};
use std::sync::Arc;

const BRANCH: &str = "\u{e725}";

pub struct Git {
    pub made: Arc<Made>,
    /// Makes a worktree of a branch that has none.
    pub worktree: Action,
}

impl Git {
    /// `#42` is the branch of that pull request.
    fn branch(&self, item: &Item, text: &str) -> Result<String, String> {
        let Some(number) = text.strip_prefix('#') else {
            return match text.contains(char::is_whitespace) {
                true => Err("A branch has no spaces".to_string()),
                false => Ok(text.to_string()),
            };
        };
        let mut pulls = self.made.story(item).pulls.into_iter();
        let pull = pulls.find(|pull| pull.0 == number);
        pull.map(|pull| pull.2).ok_or_else(|| format!("There is no pull request {text}"))
    }

    /// The repo, the folder and the branch of a new worktree.
    fn new_worktree(
        &self,
        item: Option<&Item>,
        values: &Values,
    ) -> Result<(String, String, String), String> {
        let found = item.and_then(|item| Some((item, item.path.as_ref()?, data::full_name(item)?)));
        let (item, path, name) = found.ok_or("Select a repo first")?;
        let branch = self.branch(item, typed(values, git::BRANCH))?;
        let short = branch.rsplit('/').next().unwrap_or_default();
        if short.is_empty() {
            return Err("Name a branch".to_string());
        }
        // A bare repo has its worktrees inside, and a clone beside it.
        let inside = match item.kind.as_str() {
            kind::REPO => item.fact("layout") == Some("bare"),
            _ => !path.contains('.'),
        };
        let path = format!("/code/{name}{}{short}", if inside { '/' } else { '.' });
        self.free(&path, short)?;
        Ok((format!("/code/{name}"), path, branch))
    }

    /// `owner/name` of a new repo or clone.
    fn new_repo(&self, action: &str, values: &Values) -> Result<String, String> {
        let (name, short) = if action == git::CLONE {
            let name =
                address(typed(values, git::ADDRESS)).ok_or("Give owner/name, or an address")?;
            (name.clone(), name)
        } else {
            let name = typed(values, "name");
            if name.is_empty() || name.contains(['/', ' ']) {
                return Err("A name has no slash and no space".to_string());
            }
            (format!("acorn/{name}"), name.to_string())
        };
        self.free(&format!("/code/{name}"), &short)?;
        Ok(name)
    }

    fn free(&self, path: &str, name: &str) -> Result<(), String> {
        match self.made.code.get(&ItemId::path(path)) {
            Some(_) => Err(format!("{name} is already there")),
            None => Ok(()),
        }
    }

    fn act(&self, item: Option<&Item>, action: &str, values: &Values) -> Result<End, String> {
        let made = Arc::clone(&self.made);
        let ready = |name: &str, new: &Item| {
            let done = Outcome::say(format!("{name} is ready")).select(new.id.clone());
            done.changed(new.path.clone())
        };
        Ok(match (action, item) {
            (git::WORKTREE, _) => {
                let (repo, path, branch) = self.new_worktree(item, values)?;
                Box::new(move || {
                    let new = data::worktree(&repo, &path, &branch, NOW, 0);
                    made.code.put(new.clone());
                    ready(&branch, &new)
                })
            }
            (git::CLONE | "new", _) => {
                let mut new = data::clone(&self.new_repo(action, values)?);
                if action == git::CLONE {
                    let known = data::full_name(&new).and_then(|name| made.repo(&name));
                    new.absorb(&known.unwrap_or_default());
                }
                new.changed = Some(NOW);
                Box::new(move || {
                    made.put_repo(new.clone());
                    ready(&new.name, &new)
                })
            }
            ("fetch", _) => Box::new(|| Outcome::say("2 new commits on main")),
            ("remove", Some(item)) if item.is(flag::DIRTY) => {
                let count = item.fact("changes").unwrap_or("some");
                return Err(format!(
                    "It has {count} changed files that are nowhere else. Commit them first."
                ));
            }
            ("remove", Some(item)) => {
                let item = item.clone();
                Box::new(move || {
                    made.code.remove(&item.id);
                    let say = format!("{} is gone, its branch stays", item.name);
                    Outcome::say(say).changed(item.path)
                })
            }
            _ => return Err("This action does not fit the item".to_string()),
        })
    }

    fn changes(&self, count: usize) -> Block {
        let lines = self.made.usual.changes.iter().take(count).map(|(state, file, plus, minus)| {
            let tone = match state.as_str() {
                "A" => Tone::Good,
                "D" => Tone::Bad,
                _ => Tone::Wait,
            };
            vec![
                Span { bold: true, ..Span::new(format!("{state}  "), tone) },
                Span::new(format!("{file:<20}"), Tone::Plain),
                Span::new(format!("+{plus:<5}"), Tone::Good),
                Span::new(format!("-{minus}"), Tone::Bad),
            ]
        });
        Block::Lines { lines: lines.collect() }
    }
}

/// `owner/name` out of a short name or an address.
fn address(text: &str) -> Option<String> {
    let short = text
        .trim_start_matches("https://github.com/")
        .trim_start_matches("git@github.com:")
        .trim_end_matches(".git");
    let mut parts = short.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    let good = !owner.is_empty() && !name.is_empty() && !owner.contains(':');
    good.then(|| format!("{owner}/{name}"))
}

impl Play for Git {
    fn preview(&self, item: &Item, _: &str) -> Doc {
        let story = self.made.story(item);
        let branch = item.fact("branch").unwrap_or("main");
        let mut facts = vec![Fact::new(BRANCH, branch)];
        if item.kind == kind::WORKTREE && branch != "main" {
            let ahead = dice(item, 4);
            let text = format!("{} ahead, {} behind main", ahead + 1, ahead / 2);
            facts.push(Fact::new("\u{f0ec}", text));
        }
        let mut blocks = vec![Block::facts(facts)];
        if item.is(flag::DIRTY) {
            let count = item.fact("changes").and_then(|count| count.parse().ok());
            blocks.push(self.changes(count.unwrap_or(3)));
        }
        let ids = ["a41f0c2", "7be2d95", "19c04ea", "d3370b8", "5fa91e6"];
        let commits = story.commits.iter().zip(ids).zip(0..).map(|((text, id), at)| {
            let time = item.changed.unwrap_or(NOW) - (at * at * 9 + 2) * 3600;
            Row::new("\u{f417}", text).about(format!("{id} · {}", ago(time)))
        });
        let worktrees = self.made.code.inside(&item.id).into_iter().map(|one| {
            let about = one.changed.map(ago).unwrap_or_default();
            Row::new(BRANCH, one.name).about(about).to(Link::Item(one.id))
        });
        // A branch without a worktree is one Enter away from having one.
        let pulls = story.pulls.iter().filter(|_| item.kind == kind::REPO);
        let branches = pulls.map(|(number, title, branch, _)| {
            let mut open = self.worktree.clone().of(git::PLUGIN);
            for field in open.fields.iter_mut().filter(|field| field.id == git::BRANCH) {
                field.value.clone_from(branch);
            }
            Row::new("\u{f0c2}", branch).about(format!("#{number} {title}")).to(Link::action(open))
        });
        blocks.push(Block::rows("Commits", commits));
        for (title, rows) in
            [("Worktrees", worktrees.collect::<Vec<_>>()), ("Remote branches", branches.collect())]
        {
            if !rows.is_empty() {
                blocks.push(Block::rows(title, rows));
            }
        }
        Doc::of(blocks)
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values) -> Result<End, Problem> {
        self.act(item, action, values).map_err(|wrong| {
            let stays = action == "remove";
            Problem::new(if stays { "The worktree stays" } else { "That did not work" })
                .because(wrong)
        })
    }

    fn suggest(&self, item: Option<&Item>, field: &str, values: &Values) -> Vec<Suggestion> {
        let text = typed(values, field).to_lowercase();
        let made = &self.made;
        let (icon, all) = match (field, item) {
            (git::ADDRESS, _) => {
                let away = made.github.items().into_iter().chain(made.far.clone());
                let name =
                    |one: Item| Some((data::full_name(&one)?, one.about.unwrap_or_default()));
                ("\u{f408}", away.filter_map(name).collect())
            }
            ("base", _) => (BRANCH, vec![("main".to_string(), String::new())]),
            (_, Some(item)) => {
                let pulls = made.story(item).pulls.into_iter();
                let about = |pull: (String, String, String, String)| {
                    (pull.2, format!("#{} {}", pull.0, pull.1))
                };
                (BRANCH, pulls.map(about).collect())
            }
            _ => (BRANCH, Vec::new()),
        };
        all.into_iter()
            .filter(|(value, about)| {
                *value != text && format!("{value} {about}").to_lowercase().contains(&text)
            })
            .map(|(value, about)| Suggestion::new(value).about(about).icon(icon))
            .collect()
    }

    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let repo = || self.new_repo(action, values).map(|name| format!("/code/{name}"));
        let (key, path) = match action {
            git::WORKTREE => (git::BRANCH, self.new_worktree(item, values).map(|new| new.1)),
            git::CLONE => (git::ADDRESS, repo()),
            "new" => ("name", repo()),
            _ => return Outlook::default(),
        };
        match path {
            Ok(path) => Outlook { result: format!("~{path}"), ..Outlook::default() },
            // An empty field is no mistake yet; the form says that it is needed.
            Err(_) if typed(values, key).is_empty() => Outlook::default(),
            Err(wrong) => Outlook { wrong: vec![(key.to_string(), wrong)], ..Outlook::default() },
        }
    }
}
