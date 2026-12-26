//! Changes, commits, branches and worktrees. What you create or remove here
//! is really gone or there, until the page loads again.

use super::{
    ago,
    data::{self, Data},
    dice,
    disk::Disk,
    glyph, play, tab, Later,
};
use crate::NOW;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Span, Tone},
    item::{flag, kind, Item, ItemId},
    plugin::{
        git, Action, Field, FieldKind, Info, Outcome, Outlook, Plugin, Sink, Step, Suggestion, Tab,
        Values,
    },
    problem::Problem,
};
use std::sync::Arc;

const BRANCH: &str = "\u{e725}";

pub struct Git {
    pub data: Arc<Data>,
    pub disk: Arc<Disk>,
    pub later: Later,
}

fn is_git(item: &Item) -> bool {
    item.path.is_some() && matches!(item.kind.as_str(), kind::REPO | kind::WORKTREE)
}

fn value<'a>(values: &'a Values, key: &str) -> &'a str {
    values.get(key).map_or("", |value| value.trim())
}

fn field(id: &str, label: &str, kind: FieldKind, hint: &str) -> Field {
    Field {
        id: id.to_string(),
        label: label.to_string(),
        kind,
        hint: hint.to_string(),
        required: true,
        ..Field::default()
    }
}

fn worktree_action() -> Action {
    Action {
        rank: 50,
        stay: true,
        fields: vec![
            field(
                git::BRANCH,
                "Branch",
                FieldKind::Pick,
                "A branch, a new name, or #42 for a pull request",
            ),
            Field {
                required: false,
                value: "main".to_string(),
                ..field("base", "Start from", FieldKind::Pick, "For a new branch")
            },
        ],
        ..Action::new(git::WORKTREE, "New worktree", BRANCH)
    }
}

impl Git {
    /// The repo that an item belongs to: its path, and whether its worktrees
    /// are inside.
    fn repo(item: &Item) -> Option<(String, bool)> {
        let name = data::full_name(item)?;
        let bare = match item.kind.as_str() {
            kind::REPO => item
                .facts
                .get("layout")
                .is_some_and(|layout| layout == "bare"),
            _ => !item.path.as_deref()?.contains('.'),
        };
        Some((format!("/code/{name}"), bare))
    }

    /// `#42` is the branch of that pull request.
    fn branch(&self, item: &Item, text: &str) -> Result<String, String> {
        let Some(number) = text.strip_prefix('#') else {
            return match text.contains(char::is_whitespace) {
                true => Err("A branch has no spaces".to_string()),
                false => Ok(text.to_string()),
            };
        };
        let pulls = self.data.story(item).pulls;
        let pull = pulls.into_iter().find(|pull| pull.0 == number);
        pull.map(|pull| pull.2)
            .ok_or_else(|| format!("There is no pull request {text}"))
    }

    /// The branch and the folder of a new worktree.
    fn plan(&self, item: Option<&Item>, values: &Values) -> Result<(String, String), String> {
        let item = item
            .filter(|item| is_git(item))
            .ok_or("Select a repo first")?;
        let (repo, bare) = Self::repo(item).ok_or("Select a repo first")?;
        let branch = self.branch(item, value(values, git::BRANCH))?;
        let short = branch.rsplit('/').next().unwrap_or_default();
        if short.is_empty() {
            return Err("Name a branch".to_string());
        }
        let path = match bare {
            true => format!("{repo}/{short}"),
            false => format!("{repo}.{short}"),
        };
        match self.disk.has(&path) {
            true => Err(format!("{short} is already there")),
            false => Ok((branch, path)),
        }
    }

    /// `owner/name` out of a short name or an address.
    fn address(&self, text: &str) -> Result<String, String> {
        let short = text
            .trim_start_matches("https://github.com/")
            .trim_start_matches("git@github.com:")
            .trim_end_matches(".git");
        let mut parts = short.split('/');
        match (parts.next(), parts.next()) {
            (Some(owner), Some(name))
                if !owner.is_empty() && !name.is_empty() && !owner.contains(':') =>
            {
                let name = format!("{owner}/{name}");
                match self.disk.has(&format!("/code/{name}")) {
                    true => Err(format!("{name} is already there")),
                    false => Ok(name),
                }
            }
            _ => Err("Give owner/name, or an address".to_string()),
        }
    }

    fn new_name(&self, values: &Values) -> Result<String, String> {
        let name = value(values, "name");
        if name.is_empty() || name.contains(['/', ' ']) {
            return Err("A name has no slash and no space".to_string());
        }
        match self.disk.has(&format!("/code/acorn/{name}")) {
            true => Err(format!("{name} is already there")),
            false => Ok(format!("acorn/{name}")),
        }
    }

    /// Put a repo into the folder of its owner.
    fn add_repo(disk: &Disk, name: &str, known: Option<&Item>) -> Outcome {
        let (owner, short) = name.split_once('/').unwrap_or(("acorn", name));
        let path = format!("/code/{name}");
        let folder = data::owner(owner);
        if !disk.has(&format!("/code/{owner}")) {
            disk.put(folder.clone());
        }
        let mut item = Item::new(ItemId::path(&path), kind::REPO, short);
        if let Some(known) = known {
            item.absorb(known);
        }
        item.prefix = Some(format!("{owner}/"));
        item.parent = Some(folder.id);
        item.same_as = vec![format!("git:github.com/{name}")];
        item.flags.remove(flag::REMOTE);
        item.flags.insert(flag::LOCAL.to_string());
        item.facts.insert("layout".to_string(), "clone".to_string());
        item.facts.insert("branch".to_string(), "main".to_string());
        item.changed = Some(NOW);
        item.path = Some(path.clone());
        let select = Some(item.id.clone());
        disk.put(item);
        Outcome {
            say: format!("{short} is ready"),
            select,
            changed: vec![path],
            ..Outcome::default()
        }
    }

    fn act(
        &self,
        item: Option<&Item>,
        action: &str,
        values: &Values,
        sink: Sink<Step>,
    ) -> Result<(), (Sink<Step>, String)> {
        let (disk, later) = (Arc::clone(&self.disk), &self.later);
        match (action, item) {
            (git::WORKTREE, Some(item)) => {
                let (branch, path) = match self.plan(Some(item), values) {
                    Ok(plan) => plan,
                    Err(wrong) => return Err((sink, wrong)),
                };
                let repo = Self::repo(item).map(|(repo, _)| repo).unwrap_or_default();
                play(later, &["Making the worktree"], sink, move || {
                    let new = data::worktree(&repo, &path, &branch, NOW, 0);
                    let select = Some(new.id.clone());
                    disk.put(new);
                    Outcome {
                        say: format!("{branch} is ready"),
                        select,
                        changed: vec![path],
                        ..Outcome::default()
                    }
                });
            }
            (git::CLONE, _) => {
                let name = match self.address(value(values, git::ADDRESS)) {
                    Ok(name) => name,
                    Err(wrong) => return Err((sink, wrong)),
                };
                let data = Arc::clone(&self.data);
                let says = [
                    "Counting objects: 1204",
                    "Receiving objects: 38 %",
                    "Receiving objects: 91 %",
                    "Checking out files",
                ];
                play(later, &says, sink, move || {
                    let mut all = data.away.iter().chain(&data.far);
                    let known = all.find(|one| data::full_name(one).as_ref() == Some(&name));
                    Self::add_repo(&disk, &name, known)
                });
            }
            ("new", _) => {
                let name = match self.new_name(values) {
                    Ok(name) => name,
                    Err(wrong) => return Err((sink, wrong)),
                };
                play(later, &["git init"], sink, move || {
                    Self::add_repo(&disk, &name, None)
                });
            }
            ("fetch", _) => play(
                later,
                &["Asking origin", "2 new commits on main"],
                sink,
                || Outcome {
                    say: "2 new commits on main".to_string(),
                    ..Outcome::default()
                },
            ),
            ("remove", Some(item)) => {
                if item.is(flag::DIRTY) {
                    let count = item.facts.get("changes").map_or("some", String::as_str);
                    return Err((sink, format!("It has {count} changed files that are nowhere else. Commit them first.")));
                }
                let (id, name) = (item.id.clone(), item.name.clone());
                let path = item.path.clone();
                play(later, &["Removing the folder"], sink, move || {
                    disk.remove(&id);
                    Outcome {
                        say: format!("{name} is gone, its branch stays"),
                        changed: path.into_iter().collect(),
                        ..Outcome::default()
                    }
                });
            }
            _ => return Err((sink, "This action does not fit the item".to_string())),
        }
        Ok(())
    }

    fn page(&self, item: &Item) -> Doc {
        let story = self.data.story(item);
        let fact = |icon: &str, text: String| Fact {
            icon: glyph(icon),
            text,
        };
        let branch = item.facts.get("branch").cloned();
        let ahead = dice(item, 4);
        let mut facts = vec![fact(
            BRANCH,
            branch.clone().unwrap_or_else(|| "main".to_string()),
        )];
        if item.kind == kind::WORKTREE && branch.as_deref() != Some("main") {
            facts.push(fact(
                "\u{f0ec}",
                format!("{} ahead, {} behind main", ahead + 1, ahead / 2),
            ));
        }
        let mut blocks = vec![Block::Facts { facts }];
        if item.is(flag::DIRTY) {
            let count = item
                .facts
                .get("changes")
                .and_then(|count| count.parse().ok())
                .unwrap_or(3);
            blocks.push(Block::Lines {
                lines: changes(count),
            });
        }
        let ids = ["a41f0c2", "7be2d95", "19c04ea", "d3370b8", "5fa91e6"];
        let commits = story
            .commits
            .iter()
            .zip(ids)
            .enumerate()
            .map(|(at, (text, id))| {
                let hours = i64::try_from(at * at * 9 + 2).unwrap_or(0);
                let time = item.changed.unwrap_or(NOW) - hours * 3600;
                Row {
                    icon: glyph("\u{f417}"),
                    text: text.clone(),
                    about: Some(format!("{id} · {}", ago(time))),
                    tone: Tone::Plain,
                    to: None,
                }
            });
        blocks.push(Block::Rows {
            title: Some("Commits".to_string()),
            rows: commits.collect(),
        });
        let inside = self.disk.inside(&item.id);
        if !inside.is_empty() {
            let rows = inside.iter().map(|one| Row {
                icon: glyph(BRANCH),
                text: one.name.clone(),
                about: one.changed.map(ago),
                tone: Tone::Plain,
                to: Some(Link::Item(one.id.clone())),
            });
            blocks.push(Block::Rows {
                title: Some("Worktrees".to_string()),
                rows: rows.collect(),
            });
        }
        if item.kind == kind::REPO {
            // A branch without a worktree is one Enter away from having one.
            let rows = story.pulls.iter().map(|(number, title, branch, _)| {
                let mut open = worktree_action();
                open.plugin = git::PLUGIN.to_string();
                for field in &mut open.fields {
                    if field.id == git::BRANCH {
                        field.value.clone_from(branch);
                    }
                }
                Row {
                    icon: glyph("\u{f0c2}"),
                    text: branch.clone(),
                    about: Some(format!("#{number} {title}")),
                    tone: Tone::Plain,
                    to: Some(Link::Action(Box::new(open))),
                }
            });
            let rows = rows.collect::<Vec<_>>();
            if !rows.is_empty() {
                blocks.push(Block::Rows {
                    title: Some("Remote branches".to_string()),
                    rows,
                });
            }
        }
        Doc::of(blocks)
    }
}

fn changes(count: usize) -> Vec<Vec<Span>> {
    let files = [
        ("M", "src/chart.rs", 48, 12),
        ("A", "src/moon.rs", 131, 0),
        ("M", "README.md", 4, 1),
        ("M", "tests/smoke.txt", 9, 9),
        ("D", "src/old_moon.rs", 0, 77),
        ("A", "docs/why.md", 22, 0),
    ];
    let span = |text: String, tone| Span {
        text,
        tone,
        bold: false,
    };
    let lines = files.iter().cycle().take(count.min(files.len()));
    lines
        .map(|(state, file, plus, minus)| {
            let tone = match *state {
                "A" => Tone::Good,
                "D" => Tone::Bad,
                _ => Tone::Wait,
            };
            vec![
                Span {
                    bold: true,
                    ..span(format!("{state}  "), tone)
                },
                span(format!("{file:<20}"), Tone::Plain),
                span(format!("+{plus:<5}"), Tone::Good),
                span(format!("-{minus}"), Tone::Bad),
            ]
        })
        .collect()
}

impl Plugin for Git {
    fn info(&self) -> Info {
        Info {
            id: git::PLUGIN.to_string(),
            name: "Git".to_string(),
            about: "Changes, commits, branches and worktrees".to_string(),
            icon: glyph(BRANCH),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let rank = if item.kind == kind::REPO { 40 } else { 60 };
        is_git(item)
            .then(|| tab("git", "Git", BRANCH, rank))
            .into_iter()
            .collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        sink.put(self.page(item));
        sink.done(Ok(()));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind == kind::REPO && item.path.is_none() {
            let values = Values::from([(
                git::ADDRESS.to_string(),
                item.url.clone().unwrap_or_default(),
            )]);
            return vec![Action {
                rank: 60,
                stay: true,
                values,
                ..Action::new(git::CLONE, "Clone", "\u{f019}")
            }];
        }
        if !is_git(item) {
            return Vec::new();
        }
        let mut actions = vec![
            worktree_action(),
            Action {
                rank: 20,
                stay: true,
                ..Action::new("fetch", "Fetch", "\u{f0ed}")
            },
        ];
        if item.kind == kind::WORKTREE {
            actions.push(Action {
                rank: -10,
                confirm: Some(format!(
                    "Remove the worktree {}? The branch stays, and nothing goes that is only here.",
                    item.name
                )),
                stay: true,
                ..Action::new("remove", "Remove worktree", "\u{f1f8}")
            });
        }
        actions
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        // The servers have nothing to do with git.
        if near.is_some_and(|item| item.id.as_str().starts_with("ssh:")) {
            return Vec::new();
        }
        let mut creators = Vec::new();
        if near.is_some_and(is_git) {
            creators.push(Action {
                rank: 60,
                ..worktree_action()
            });
        }
        creators.push(Action {
            rank: 50,
            stay: true,
            fields: vec![field(
                "name",
                "Name",
                FieldKind::Text,
                "It goes into ~/code/acorn",
            )],
            ..Action::new("new", "New repo", "\u{f067}")
        });
        let away = near.filter(|item| item.path.is_none() && item.kind == kind::REPO);
        creators.push(Action {
            rank: if away.is_some() { 70 } else { 45 },
            stay: true,
            fields: vec![Field {
                value: away.and_then(|item| item.url.clone()).unwrap_or_default(),
                ..field(
                    git::ADDRESS,
                    "Repo",
                    FieldKind::Pick,
                    "owner/name on GitHub, or any address",
                )
            }],
            ..Action::new(git::CLONE, "Clone a repo", "\u{f019}")
        });
        creators
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        if let Err((sink, wrong)) = self.act(item, action, values, sink) {
            let what = match action {
                "remove" => "The worktree stays",
                _ => "That did not work",
            };
            sink.done(Err(Problem::new(what).because(wrong)));
        }
    }

    fn suggest(
        &self,
        item: Option<&Item>,
        _: &str,
        name: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        let text = value(values, name).to_lowercase();
        let all = match (name, item) {
            (git::ADDRESS, _) => {
                let away = self.data.away.iter().chain(&self.data.far);
                let away = away.filter_map(|one| Some((data::full_name(one)?, one.about.clone())));
                away.map(|(name, about)| (name, about.unwrap_or_default()))
                    .collect()
            }
            ("base", _) => vec![("main".to_string(), String::new())],
            (_, Some(item)) => {
                let pulls = self.data.story(item).pulls.into_iter();
                pulls
                    .map(|pull| (pull.2, format!("#{} {}", pull.0, pull.1)))
                    .collect()
            }
            _ => Vec::new(),
        };
        let fit = all.into_iter().filter(|(value, about)| {
            *value != text && format!("{value} {about}").to_lowercase().contains(&text)
        });
        sink.put(
            fit.map(|(value, about)| Suggestion {
                value,
                about,
                icon: glyph(if name == git::ADDRESS {
                    "\u{f408}"
                } else {
                    BRANCH
                }),
                ..Suggestion::default()
            })
            .collect(),
        );
        sink.done(Ok(()));
    }

    fn outlook(&self, item: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let (key, result) = match action {
            git::WORKTREE => (git::BRANCH, self.plan(item, values).map(|(_, path)| path)),
            git::CLONE => (
                git::ADDRESS,
                self.address(value(values, git::ADDRESS))
                    .map(|name| format!("/code/{name}")),
            ),
            "new" => (
                "name",
                self.new_name(values).map(|name| format!("/code/{name}")),
            ),
            _ => return Outlook::default(),
        };
        match result {
            Ok(path) => Outlook {
                result: format!("~{path}"),
                wrong: Vec::new(),
            },
            // An empty field is no mistake yet; the form says that it is needed.
            Err(_) if value(values, key).is_empty() => Outlook::default(),
            Err(wrong) => Outlook {
                result: String::new(),
                wrong: vec![(key.to_string(), wrong)],
            },
        }
    }
}
