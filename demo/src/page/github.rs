//! GitHub: repos that are not on this disk, their pages, and a live search
//! that takes a moment, as the real one does. And the websites of all repos.

use super::{
    data::{self, Data},
    glyph, play, tab, Later,
};
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Tone},
    item::{flag, kind, Item},
    plugin::{Action, Batch, Effect, Info, Load, Outcome, Plugin, Scan, Sink, Step, Tab, Values},
    problem::Problem,
};
use serde_json::json;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

pub struct GitHub {
    data: Arc<Data>,
    later: Later,
    /// What the user starred or unstarred here.
    flipped: Arc<Mutex<BTreeSet<String>>>,
}

impl GitHub {
    pub fn new(data: Arc<Data>, later: Later) -> Self {
        Self {
            data,
            later,
            flipped: Arc::default(),
        }
    }

    fn items(&self) -> Vec<Item> {
        let flipped = self.flipped.lock().expect("no job panics with the lock");
        let mut items = self.data.away.clone();
        for item in &mut items {
            if flipped.contains(item.id.as_str()) && !item.flags.remove(flag::STARRED) {
                item.flags.insert(flag::STARRED.to_string());
            }
        }
        items
    }
}

fn is_on_github(item: &Item) -> bool {
    item.kind != kind::GROUP && data::full_name(item).is_some()
}

impl Plugin for GitHub {
    fn info(&self) -> Info {
        Info {
            id: "github".to_string(),
            name: "GitHub".to_string(),
            about: "Your repos, those of your organizations, and all others by search".to_string(),
            icon: glyph("\u{f408}"),
            source: Some(json!({
                "type": "object",
                "properties": {
                    "show": {
                        "type": "array",
                        "items": { "enum": ["mine", "contributed", "organizations", "starred"] },
                        "title": "Show",
                        "description": "Such as mine, organizations, starred",
                    },
                },
            })),
            slow: true,
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if let Some(text) = &scan.search {
            let text = text.to_lowercase();
            let found = self.data.far.iter().filter(|item| {
                let about = item.about.as_deref().unwrap_or_default();
                let all = format!(
                    "{} {} {about}",
                    item.prefix.as_deref().unwrap_or_default(),
                    item.name
                );
                let all = all.to_lowercase();
                text.split_whitespace().all(|word| all.contains(word))
            });
            let found = found.cloned().collect::<Vec<_>>();
            return (self.later)(
                650,
                Box::new(move || {
                    sink.put(Batch::Put(found));
                    sink.done(Ok(()));
                }),
            );
        }
        let wanted = scan.options.get("show").and_then(|show| show.as_array());
        let shows = |word: &str| {
            wanted.is_none_or(|words| words.iter().any(|one| one.as_str() == Some(word)))
        };
        let items = self.items().into_iter().filter(|item| {
            (item.is(flag::MINE) && shows("mine"))
                || (item.is(flag::STARRED) && shows("starred"))
                || (!item.is(flag::MINE) && !item.is(flag::STARRED) && shows("organizations"))
        });
        let items = items.collect();
        // The list is there at once and grows, as over a network.
        let wait = if scan.changed.is_empty() { 900 } else { 0 };
        (self.later)(
            wait,
            Box::new(move || {
                sink.put(Batch::Put(items));
                sink.put(Batch::Complete);
                sink.done(Ok(()));
            }),
        );
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        if !is_on_github(item) {
            return Vec::new();
        }
        let on_open = |tab: Tab| Tab {
            load: Load::OnOpen,
            ..tab
        };
        vec![
            tab(
                "page",
                "GitHub",
                "\u{f408}",
                if item.path.is_some() { 18 } else { 45 },
            ),
            on_open(tab("pulls", "Pull requests", "\u{f407}", 15)),
            on_open(tab("issues", "Issues", "\u{f41b}", 14)),
        ]
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let story = self.data.story(item);
        let name = data::full_name(item).unwrap_or_default();
        let url = |rest: String| Some(Link::Url(format!("https://github.com/{name}/{rest}")));
        let nothing = |text: &str| Block::Note {
            text: text.to_string(),
        };
        let first = tab == "page";
        let doc = match tab {
            "pulls" if story.pulls.is_empty() => Doc::of([nothing("No open pull requests")]),
            "pulls" => Doc::of([Block::Rows {
                title: Some("Open".to_string()),
                rows: story
                    .pulls
                    .iter()
                    .map(|(number, title, branch, checks)| {
                        let (tone, went) = match checks.as_str() {
                            "good" => (Tone::Good, "checks passed"),
                            "bad" => (Tone::Bad, "a check failed"),
                            _ => (Tone::Wait, "checks run"),
                        };
                        Row {
                            icon: glyph("\u{f407}"),
                            text: format!("#{number} {title}"),
                            about: Some(format!("{branch} · {went}")),
                            tone,
                            to: url(format!("pull/{number}")),
                        }
                    })
                    .collect(),
            }]),
            "issues" if story.issues.is_empty() => Doc::of([nothing("No open issues")]),
            "issues" => Doc::of([Block::Rows {
                title: Some("Open".to_string()),
                rows: story
                    .issues
                    .iter()
                    .map(|(number, title)| Row {
                        icon: glyph("\u{f41b}"),
                        text: format!("#{number} {title}"),
                        about: None,
                        tone: Tone::Good,
                        to: url(format!("issues/{number}")),
                    })
                    .collect(),
            }]),
            _ => {
                let fact = |icon: &str, key: &str| {
                    let text = item.facts.get(key)?.clone();
                    Some(Fact {
                        icon: glyph(icon),
                        text,
                    })
                };
                let mut facts = [fact("\u{f41e}", "stars"), fact("\u{f121}", "lang")]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>();
                facts.push(Fact {
                    icon: glyph("\u{f407}"),
                    text: format!("{} pull requests", story.pulls.len()),
                });
                Doc::of([
                    Block::Note {
                        text: item.about.clone().unwrap_or_default(),
                    },
                    Block::Facts { facts },
                    Block::Markdown {
                        text: story.readme,
                        base: None,
                        pictures: None,
                    },
                ])
            }
        };
        let wait = if first { 250 } else { 500 };
        (self.later)(
            wait,
            Box::new(move || {
                sink.put(doc);
                sink.done(Ok(()));
            }),
        );
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        if !is_on_github(item) {
            return Vec::new();
        }
        let mut actions = vec![Action {
            rank: if item.path.is_none() { 55 } else { 5 },
            ..Action::new("open", "Open on GitHub", "\u{f408}")
        }];
        if item.path.is_none() {
            let label = if item.is(flag::STARRED) {
                "Remove the star"
            } else {
                "Star"
            };
            actions.push(Action {
                rank: -20,
                stay: true,
                ..Action::new("star", label, "\u{f41e}")
            });
        }
        actions
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let Some(item) = item else {
            return sink.done(Err(Problem::new("Select a repo first")));
        };
        if action == "star" {
            let (flipped, id) = (Arc::clone(&self.flipped), item.id.to_string());
            let say = if item.is(flag::STARRED) {
                "The star is gone"
            } else {
                "Starred"
            };
            return play(&self.later, &["Asking GitHub"], sink, move || {
                let mut flipped = flipped.lock().expect("no job panics with the lock");
                if !flipped.remove(&id) {
                    flipped.insert(id.clone());
                }
                Outcome {
                    say: say.to_string(),
                    changed: vec![id],
                    ..Outcome::default()
                }
            });
        }
        let name = data::full_name(item).unwrap_or_default();
        sink.put(Step::Finished(Outcome {
            then: Some(Effect::OpenUrl(format!("https://github.com/{name}"))),
            ..Outcome::default()
        }));
        sink.done(Ok(()));
    }
}

/// The website of an item, live beside the list.
pub struct Web(pub Later);

impl Plugin for Web {
    fn info(&self) -> Info {
        Info {
            id: "web".to_string(),
            name: "Websites".to_string(),
            about: "The live website of an item".to_string(),
            icon: glyph("\u{f0ac}"),
            ..Info::default()
        }
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        let site = item.site.iter();
        site.map(|site| Tab {
            promote: true,
            load: match site.trusted {
                true => Load::Auto,
                false => Load::OnConfirm,
            },
            ..tab(
                "site",
                site.url.trim_start_matches("https://"),
                "\u{f0ac}",
                30,
            )
        })
        .collect()
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        let doc = Doc::of(item.site.clone().map(Block::Site));
        // Long enough to see that the tab waits and then comes to the front.
        (self.0)(
            500,
            Box::new(move || {
                sink.put(doc);
                sink.done(Ok(()));
            }),
        );
    }
}
