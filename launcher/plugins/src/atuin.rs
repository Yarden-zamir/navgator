//! Shell history and the threads of coding agents, from Atuin. Everything goes
//! through its command line, which the releases of Atuin and its forks share.

use crate::{
    paths,
    run::{End, Task},
    spotlight::time,
};
use navgator_core::{
    doc::{Block, Doc, Tone},
    item::{Icon, Item, ItemId, State, Tier},
    plugin::{
        Action, Batch, Cancel, Effect, Hand, Info, Kind, Load, Outcome, Plugin, Scan, Sink, Step,
        Tab, Values,
    },
    problem::Problem,
    query::{Query, Test},
};
use navgator_product::kind;
use schemars::JsonSchema;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::{collections::HashSet, process::Command, time::Duration};

const ID: &str = "atuin";
const AGENT: &str = "agent";
const SHELL: &str = "shell";
const TALK: &str = "talk";
const AGENTS: &str = "agents";
const COMMANDS: &str = "commands";
/// Threads in the list, the newest ones.
const LISTED: usize = 300;
const FOUND: usize = 8;
const SHOWN: usize = 60;
/// Someone still works with a thread that had news in this time.
const ACTIVE: i64 = 5 * 60;
const DAY: i64 = 86_400;
const LONGEST: usize = 100;
/// The last messages of a thread.
const MESSAGES: usize = 24;
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Default, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
struct Options {}

#[derive(Default)]
pub struct Atuin;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
struct Thread {
    session_id: String,
    harness: String,
    cwd: Option<String>,
    git_branch: Option<String>,
    model: Option<String>,
    title: Option<String>,
    preview: Option<String>,
    last_reply: Option<String>,
    started_at: Option<String>,
    updated_at: Option<String>,
    message_count: Option<u64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Found {
    session: Thread,
}

#[derive(Debug, Deserialize)]
struct Line {
    id: String,
    timestamp: String,
    #[serde(default)]
    duration_ns: i64,
    #[serde(default)]
    exit: i64,
    command: String,
    cwd: String,
}

/// Its answer, one JSON object for each line. Without the program there is
/// nothing, and that is no mistake.
fn ask<T: DeserializeOwned>(args: &[&str], cancel: &Cancel) -> Result<Vec<T>, Problem> {
    let mut command = Command::new("atuin");
    // Outside a shell it wants to know a session, and any will do.
    command.args(args).env("ATUIN_SESSION", "00000000000070008000000000000000");
    let task = Task { cancel: Some(cancel), ..Task::new(command, PATIENCE) };
    let said = match task.run() {
        Ok(said) => said,
        Err(End::Missing | End::Cancelled) => return Ok(Vec::new()),
        // It says so when nothing fits.
        Err(End::Bad { out, .. }) if out.is_empty() => return Ok(Vec::new()),
        Err(_) => return Err(Problem::new("Atuin does not answer").try_again()),
    };
    let said = String::from_utf8_lossy(&said);
    Ok(said.lines().filter_map(|line| serde_json::from_str(line).ok()).collect())
}

/// The first line that says something.
fn short(text: &str) -> Option<String> {
    let mut lines = text.lines().map(str::trim);
    // Harnesses put notes of their own first, such as `<system-note>`.
    let line = lines.find(|line| !line.is_empty() && !line.starts_with(['<', '[']))?;
    let line = line.trim_start_matches(['#', '*', '-', '>', ' ']);
    let cut = line.char_indices().nth(LONGEST).map(|(at, _)| at);
    Some(cut.map_or_else(|| line.to_string(), |cut| format!("{}…", &line[..cut])))
}

/// What people call it, and its picture.
fn harness(id: &str) -> (&str, Icon) {
    let app = |id: &str| Icon::App(id.to_string());
    match id {
        "claude-code" => ("Claude", app("com.anthropic.claudefordesktop")),
        "codex" => ("Codex", Icon::Url("https://chatgpt.com/favicon.ico".to_string())),
        "copilot" => ("Copilot", Icon::Url("https://github.com/favicon.ico".to_string())),
        "opencode" => ("OpenCode", Icon::Url("https://opencode.ai/favicon.ico".to_string())),
        other => (other, Icon::Glyph("\u{f06a9}".to_string())),
    }
}

impl Thread {
    fn item(&self, now: i64) -> Option<Item> {
        // T3 Code sums its own threads up in others that nobody opens.
        let own =
            self.title.as_deref().is_some_and(|title| title.ends_with("(background compaction)"));
        if self.session_id.is_empty() || own {
            return None;
        }
        let texts = [&self.title, &self.preview];
        let name = texts.into_iter().flatten().find_map(|text| short(text));
        let (who, icon) = harness(&self.harness);
        let name = name.unwrap_or_else(|| format!("A thread of {who}"));
        let mut item = Item::new(ItemId::new(format!("agent:{}", self.session_id)), AGENT, name);
        item.icon = Some(icon);
        item.about = self.last_reply.as_deref().and_then(short);
        item.changed = self.updated_at.as_deref().and_then(time);
        item.created = self.started_at.as_deref().and_then(time);
        item.tier = Tier::Mine;
        if let Some(folder) = &self.cwd {
            item.on = vec![format!("path:{folder}").into()];
            item.facts.insert("folder".to_string(), folder.clone());
        }
        let count = self.message_count.map(|count| count.to_string());
        for (key, value) in [
            ("agent", Some(who.to_lowercase())),
            ("harness", Some(self.harness.clone())),
            ("model", self.model.clone()),
            ("branch", self.git_branch.clone()),
            ("messages", count),
        ] {
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                item.facts.insert(key.to_string(), value);
            }
        }
        let quiet = item.changed.map_or(i64::MAX, |changed| now - changed);
        item.part = quiet < DAY;
        item.aside = !item.part;
        if quiet < ACTIVE {
            item.state = Some(State { tone: Tone::Good, text: "active".to_string() });
            item.flags.insert("active".to_string());
        }
        Some(item)
    }
}

impl Line {
    fn item(&self) -> Item {
        let command = self.command.trim();
        let name = short(command).unwrap_or_else(|| command.to_string());
        let mut item = Item::new(ItemId::new(format!("shell:{}", self.id)), SHELL, name);
        item.icon = Icon::glyph("\u{f120}");
        item.changed = time(&self.timestamp);
        item.aside = true;
        item.tier = Tier::Ours;
        item.on = vec![format!("path:{}", self.cwd).into()];
        item.about = Some(format!("in {}", paths::show(self.cwd.as_ref())));
        let seconds = self.duration_ns / 1_000_000_000;
        for (key, value) in [
            ("holds", command.to_string()),
            ("folder", self.cwd.clone()),
            ("exit", self.exit.to_string()),
            ("seconds", seconds.to_string()),
        ] {
            item.facts.insert(key.to_string(), value);
        }
        if self.exit != 0 {
            item.state = Some(State { tone: Tone::Bad, text: "failed".to_string() });
        }
        item
    }
}

fn threads(args: &[&str], cancel: &Cancel) -> Result<Vec<Item>, Problem> {
    let limit = LISTED.to_string();
    let usual = ["threads", "list", "--style", "ndjson", "--exclude-subagents", "--limit", &limit];
    let found = ask::<Thread>(&[&usual, args].concat(), cancel)?;
    let now = paths::now();
    let mut items = found.iter().filter_map(|thread| thread.item(now)).collect::<Vec<_>>();
    // Of many threads in one folder, the latest stands for the work there.
    items.sort_by_key(|item| std::cmp::Reverse(item.changed));
    let mut folders = HashSet::new();
    for item in &mut items {
        let first = folders.insert(item.fact("folder").map(str::to_string));
        item.aside |= !first;
        item.part &= first;
    }
    Ok(items)
}

/// The commands that a person typed. Agents run too many to look through.
fn commands(args: &[&str], cancel: &Cancel) -> Result<Vec<Item>, Problem> {
    let usual = ["search", "--style", "ndjson", "--author", "$all-user"];
    let lines = ask::<Line>(&[&usual, args].concat(), cancel)?;
    Ok(lines.iter().map(Line::item).collect())
}

fn search(text: &str, cancel: &Cancel) -> Result<Vec<Item>, Problem> {
    let query = Query::parse(text);
    let words = query.terms.iter().filter_map(|term| match &term.test {
        Test::Text { text, .. } if !term.not => Some(text.as_str()),
        _ => None,
    });
    let words = words.collect::<Vec<_>>().join(" ");
    if words.chars().count() < 3 {
        return Ok(Vec::new());
    }
    let limit = FOUND.to_string();
    let common = ["--filter-mode", "global", "--search-mode", "full-text", "--limit", &limit, "--"];
    let mut items = commands(&[&common[..], &[&words]].concat(), cancel)?;
    let args = ["threads", "search", "--style", "ndjson", "--limit", &limit, "--", &words];
    let now = paths::now();
    let found = ask::<Found>(&args, cancel)?;
    items.extend(found.iter().filter_map(|one| one.session.item(now)).map(|mut item| {
        // It fits because of what was said in it.
        item.facts.insert("holds".to_string(), text.to_string());
        Item { aside: true, part: false, ..item }
    }));
    Ok(items)
}

/// The folder of something that people work in.
fn place(item: &Item) -> Option<&str> {
    let fits = matches!(item.kind.as_str(), kind::REPO | kind::WORKTREE | kind::FOLDER);
    item.path.as_deref().filter(|_| fits)
}

fn thread_id(item: &Item) -> Option<&str> {
    item.id.as_str().strip_prefix("agent:")
}

/// The end of the conversation, as text.
fn talk(id: &str, cancel: &Cancel) -> Result<Doc, Problem> {
    let found = ask::<Value>(&["threads", "show", "--style", "ndjson", "--", id], cancel)?;
    // One object with everything, or one for each message.
    let whole = found.first().and_then(|first| first["messages"].as_array()).cloned();
    let messages = whole.unwrap_or(found);
    let mut said = messages.iter().filter_map(|message| {
        let who = message["role"].as_str()?;
        let parts = message["content"].as_array()?.iter();
        let text = parts.filter_map(|part| part["text"].as_str()).collect::<Vec<_>>().join("\n\n");
        (!text.trim().is_empty()).then(|| (who.to_string(), text))
    });
    let said = said.by_ref().collect::<Vec<_>>();
    if said.is_empty() {
        return Ok(Doc::of([Block::note("Nothing was said in it yet")]));
    }
    let skipped = said.len().saturating_sub(MESSAGES);
    let mut blocks = Vec::new();
    if skipped > 0 {
        blocks.push(Block::note(format!("{} before that", paths::count(skipped, "message"))));
    }
    for (who, text) in said.into_iter().skip(skipped) {
        let who = if who == "user" { "You" } else { "Agent" };
        blocks.push(Block::rows(who, []));
        blocks.push(Block::Markdown { text, base: None, pictures: None });
    }
    Ok(Doc { blocks })
}

fn resume(item: &Item) -> Option<Effect> {
    let id = thread_id(item)?.to_string();
    let (program, args) = match item.fact("harness")? {
        "claude-code" => ("claude", vec!["--resume".to_string(), id]),
        "codex" => ("codex", vec!["resume".to_string(), id]),
        _ => ("atuin", vec!["threads".to_string(), "resume".to_string(), id]),
    };
    let folder = item.fact("folder").filter(|folder| std::path::Path::new(folder).is_dir());
    let folder = folder.map(str::to_string);
    Some(Effect::Terminal { program: Some(program.to_string()), args, folder })
}

impl Plugin for Atuin {
    fn info(&self) -> Info {
        Info {
            id: ID.to_string(),
            name: "Atuin".to_string(),
            about: "Your shell history and the threads of coding agents, each with its project (atuin search and atuin threads)"
                .to_string(),
            icon: Icon::glyph("\u{f1da}"),
            source: Some(json!(schemars::schema_for!(Options))),
            kinds: vec![Kind::new(AGENT, "Agent", ""), Kind::new(SHELL, "Shell command", "")],
            near: true,
            // Commands can hold secrets, so no preview of them is kept.
            private: true,
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        let items = match &scan.search {
            Some(text) => search(text, &sink.cancel).map(|items| sink.put(Batch::Put(items))),
            None => threads(&[], &sink.cancel).map(|items| {
                sink.put(Batch::Put(items));
                sink.put(Batch::Complete);
            }),
        };
        sink.done(items);
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        if thread_id(item).is_some() {
            return vec![Tab::new(TALK, "Conversation", "\u{f086}").rank(70)];
        }
        let on_open =
            |id, title, icon, rank| Tab::new(id, title, icon).rank(rank).load(Load::OnOpen);
        let tabs = [
            on_open(AGENTS, "Agents", "\u{f06a9}", 12),
            on_open(COMMANDS, "Shell", "\u{f120}", 11),
        ];
        place(item).map(|_| tabs.to_vec()).unwrap_or_default()
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        if let Some(id) = thread_id(item) {
            return sink.end(talk(id, &sink.cancel));
        }
        let folder = place(item).unwrap_or_default();
        let limit = SHOWN.to_string();
        let items = match tab {
            AGENTS => threads(&["--workspace", folder], &sink.cancel),
            _ => commands(
                &["--cwd", folder, "--filter-mode", "global", "--limit", &limit, "--reverse"],
                &sink.cancel,
            ),
        };
        sink.end(items.map(|mut items| {
            items.sort_by_key(|item| std::cmp::Reverse(item.changed));
            items.truncate(SHOWN);
            Doc::of([match items.is_empty() {
                true => Block::note("Nothing yet"),
                false => Block::items("", items),
            }])
        }));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if item.kind == AGENT {
            return vec![
                Action::new("resume", "Go on with it in a terminal", "\u{f04b}").rank(1000)
            ];
        }
        if item.kind != SHELL {
            return Vec::new();
        }
        let again = Action::new("again", "Run it again in its folder", "\u{f04b}").rank(900);
        vec![
            Action::new("paste", "Paste", "\u{f0ea}").rank(1000),
            Action::new("copy", "Copy", "\u{f0c5}").rank(990),
            again.confirm(format!("Run this again?\n{}", item.fact("holds").unwrap_or_default())),
        ]
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let effect = item.and_then(|item| {
            let command = item.fact("holds").unwrap_or_default().to_string();
            Some(match action {
                "resume" => resume(item)?,
                "again" => Effect::Terminal {
                    program: Some("/bin/zsh".to_string()),
                    args: vec!["-ic".to_string(), command],
                    folder: item.fact("folder").map(str::to_string),
                },
                _ => Effect::Hand { what: Hand::Text(command), paste: action == "paste" },
            })
        });
        let gone = || Problem::new("This cannot be done with it");
        sink.finish(effect.map(|effect| Outcome::default().then(effect)).ok_or_else(gone));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thread(text: &str) -> Thread {
        serde_json::from_str(text).expect("a thread")
    }

    // spec: docs/specs/items.md#4
    #[test]
    fn a_thread_belongs_to_its_folder() {
        let now = time("2026-12-30T11:04:00Z").expect("a time");
        let text = r##"{"session_id":"a1","harness":"claude-code","cwd":"/c/tide/moon","title":null,
            "preview":"\n# Fix the moon tests\nplease","last_reply":"Done.","new_field":1,
            "updated_at":"2026-12-30T11:02:09.5Z","message_count":7}"##;
        let item = thread(text).item(now).expect("an item");
        assert_eq!(item.name, "Fix the moon tests");
        assert_eq!(item.on, ["path:/c/tide/moon"]);
        assert!(item.part && !item.aside && item.is("active"));
        let old = thread(text).item(now + 2 * DAY).expect("an item");
        assert!(old.aside && !old.part && old.state.is_none());
        assert!(thread("{}").item(now).is_none());
        let Some(Effect::Terminal { program, args, .. }) = resume(&item) else {
            panic!("it goes on in a terminal")
        };
        assert_eq!((program.as_deref(), args.len()), (Some("claude"), 2));
    }

    #[test]
    fn a_command_says_where_it_ran_and_how_it_ended() {
        let text = r#"{"id":"x","timestamp":"2026-12-29 11:39:33","duration_ns":9000000000,
            "exit":1,"command":"just test\n","cwd":"/c/tide"}"#;
        let item = serde_json::from_str::<Line>(text).expect("a line").item();
        assert_eq!((item.name.as_str(), item.fact("seconds")), ("just test", Some("9")));
        assert_eq!(item.state.as_ref().map(|state| state.tone), Some(Tone::Bad));
        assert!(Atuin.actions(&item)[2].confirm.is_some(), "it can do harm twice");
    }
}
