//! Servers instead of projects: environments, their hosts and the services on
//! them. One service is down, and a restart brings it back.

use super::{dice, glyph, play, tab, Later};
use crate::NOW;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Span, Tone},
    item::{kind, Item, ItemId},
    plugin::{
        Action, Batch, Effect, Field, Info, Outcome, Outlook, Plugin, Scan, Sink, Step, Tab, Values,
    },
    problem::Problem,
};
use serde_json::json;
use std::sync::{Arc, Mutex};

const DOWN: &str = "down";

/// Environment, host, region and its services.
const FLEET: &[(&str, &str, &str, &[&str])] = &[
    (
        "production",
        "lantern-1",
        "eu-west",
        &["web", "worker", "postgres"],
    ),
    ("production", "lantern-2", "eu-west", &["web", "worker"]),
    ("production", "lantern-3", "us-east", &["web", "queue"]),
    (
        "production",
        "gauge-1",
        "eu-west",
        &["ingest", "clickhouse"],
    ),
    (
        "staging",
        "buoy-1",
        "eu-west",
        &["web", "worker", "postgres"],
    ),
    ("staging", "buoy-2", "eu-west", &["queue"]),
    (
        "development",
        "dinghy",
        "home",
        &["web", "postgres", "mailpit"],
    ),
    ("development", "raspberry", "home", &["mqtt", "lamp"]),
];

pub struct Fleet {
    items: Arc<Mutex<Vec<Item>>>,
    later: Later,
}

fn group(name: &str) -> Item {
    let mut item = Item::new(ItemId::new(format!("ssh:env/{name}")), kind::GROUP, name);
    item.icon = glyph(match name {
        "production" => "\u{f0c2}",
        "staging" => "\u{f0c3}",
        _ => "\u{f109}",
    });
    item
}

fn host(environment: &str, name: &str, region: &str) -> Item {
    let mut item = Item::new(ItemId::new(format!("ssh:{name}")), "host", name);
    item.parent = Some(group(environment).id);
    item.prefix = Some(format!("{environment}/"));
    item.icon = glyph("\u{f233}");
    item.tags = vec![region.to_string()];
    item.changed = Some(NOW - 600 - dice(&item, 40) as i64 * 7200);
    for (key, value) in [
        ("environment", environment),
        ("region", region),
        ("host", name),
    ] {
        item.facts.insert(key.to_string(), value.to_string());
    }
    item
}

fn service(host: &Item, name: &str) -> Item {
    let id = ItemId::new(format!("{}/{name}", host.id));
    let mut item = Item::new(id, "service", name);
    item.parent = Some(host.id.clone());
    item.icon = glyph("\u{f013}");
    item.facts.clone_from(&host.facts);
    item.changed = host.changed.map(|time| time - 300);
    if host.name == "lantern-3" && name == "queue" {
        item.flags.insert(DOWN.to_string());
        item.icon = glyph("\u{f071}");
        item.about = Some("Down for 4 minutes".to_string());
        item.changed = Some(NOW - 240);
    }
    item
}

impl Fleet {
    pub fn new(later: Later) -> Self {
        let mut items = Vec::<Item>::new();
        for (environment, name, region, services) in FLEET {
            let group = group(environment);
            if !items.iter().any(|item| item.id == group.id) {
                items.push(group);
            }
            let host = host(environment, name, region);
            items.extend(services.iter().map(|name| service(&host, name)));
            items.push(host);
        }
        Self {
            items: Arc::new(Mutex::new(items)),
            later,
        }
    }

    fn items(&self) -> Vec<Item> {
        self.items
            .lock()
            .expect("no job panics with the lock")
            .clone()
    }

    fn status(&self, item: &Item) -> Doc {
        let down = item.is(DOWN);
        let fact = |icon: &str, text: String| Fact {
            icon: glyph(icon),
            text,
        };
        let mut blocks = vec![Block::Facts {
            facts: vec![
                match down {
                    true => fact("\u{f071}", "down for 4 minutes".to_string()),
                    false => fact("\u{f00c}", format!("up for {} days", 3 + dice(item, 90))),
                },
                fact(
                    "\u{f0ac}",
                    item.facts.get("region").cloned().unwrap_or_default(),
                ),
            ],
        }];
        let bars = ["CPU", "Memory", "Disk"]
            .iter()
            .zip(1..)
            .map(|(name, salt)| {
                let used = if down {
                    0
                } else {
                    8 + (dice(item, 97) * salt * 7) % 78
                };
                let full = used / 4;
                let tone = match used {
                    0..=59 => Tone::Good,
                    60..=79 => Tone::Wait,
                    _ => Tone::Bad,
                };
                let span = |text: String, tone| Span {
                    text,
                    tone,
                    bold: false,
                };
                vec![
                    span(format!("{name:<8}"), Tone::Quiet),
                    span("█".repeat(full), tone),
                    span("░".repeat(25 - full), Tone::Quiet),
                    span(format!(" {used:>3} %"), Tone::Plain),
                ]
            });
        blocks.push(Block::Lines {
            lines: bars.collect(),
        });
        let all = self.items();
        let inside = all
            .iter()
            .filter(|one| one.parent.as_ref() == Some(&item.id));
        let rows = inside.map(|one| Row {
            icon: one.icon.clone(),
            text: one.name.clone(),
            about: Some(if one.is(DOWN) { "down" } else { "running" }.to_string()),
            tone: if one.is(DOWN) { Tone::Bad } else { Tone::Good },
            to: Some(Link::Item(one.id.clone())),
        });
        let rows = rows.collect::<Vec<_>>();
        if !rows.is_empty() {
            blocks.push(Block::Rows {
                title: Some("Services".to_string()),
                rows,
            });
        }
        Doc::of(blocks)
    }
}

fn logs(item: &Item) -> Doc {
    let line = |time: &str, tone, text: &str| {
        let quiet = Span {
            text: format!("{time}  "),
            tone: Tone::Quiet,
            bold: false,
        };
        vec![
            quiet,
            Span {
                text: text.to_string(),
                tone,
                bold: false,
            },
        ]
    };
    let lines = if item.is(DOWN) {
        vec![
            line("03:11:58", Tone::Plain, "took job 88213"),
            line("03:12:04", Tone::Wait, "memory at 97 %"),
            line("03:12:05", Tone::Bad, "out of memory, stopping"),
            line("03:12:05", Tone::Bad, "exited with 137"),
        ]
    } else {
        vec![
            line("03:15:40", Tone::Plain, "GET /tides/north-quay 200 in 4 ms"),
            line(
                "03:15:41",
                Tone::Plain,
                "GET /tides/lamp-island 200 in 3 ms",
            ),
            line("03:15:47", Tone::Wait, "GET /moon 429, slow down"),
            line("03:15:52", Tone::Good, "health check passed"),
        ]
    };
    Doc::of([Block::Lines { lines }])
}

impl Plugin for Fleet {
    fn info(&self) -> Info {
        Info {
            id: "fleet".to_string(),
            name: "Server fleet".to_string(),
            about: "Hosts and services over SSH".to_string(),
            icon: glyph("\u{f233}"),
            source: Some(json!({
                "type": "object",
                "properties": { "inventory": { "type": "string", "title": "Inventory", "description": "Such as ~/fleet.txt" } },
            })),
            ..Info::default()
        }
    }

    fn scan(&self, scan: &Scan, sink: Sink<Batch>) {
        if scan.search.is_none() {
            sink.put(Batch::Put(self.items()));
            sink.put(Batch::Complete);
        }
        sink.done(Ok(()));
    }

    fn tabs(&self, item: &Item) -> Vec<Tab> {
        match item.kind.as_str() {
            "host" | "service" => vec![
                tab("status", "Status", "\u{f21e}", 60),
                tab("logs", "Logs", "\u{f0f6}", 50),
            ],
            kind::GROUP if item.path.is_none() => vec![tab("status", "Overview", "\u{f0ca}", 60)],
            _ => Vec::new(),
        }
    }

    fn preview(&self, item: &Item, tab: &str, sink: Sink<Doc>) {
        let doc = match tab {
            "logs" => logs(item),
            _ if item.kind == kind::GROUP => {
                let all = self.items();
                let hosts = all
                    .iter()
                    .filter(|one| one.parent.as_ref() == Some(&item.id));
                Doc::of([Block::Rows {
                    title: Some("Hosts".to_string()),
                    rows: hosts
                        .map(|host| {
                            let bad = all
                                .iter()
                                .any(|one| one.parent.as_ref() == Some(&host.id) && one.is(DOWN));
                            Row {
                                icon: host.icon.clone(),
                                text: host.name.clone(),
                                about: Some(
                                    if bad { "a service is down" } else { "all good" }.to_string(),
                                ),
                                tone: if bad { Tone::Bad } else { Tone::Good },
                                to: Some(Link::Item(host.id.clone())),
                            }
                        })
                        .collect(),
                }])
            }
            _ => self.status(item),
        };
        sink.put(doc);
        sink.done(Ok(()));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let ranked = |id: &str, label: &str, icon: &str, rank| Action {
            rank,
            ..Action::new(id, label, icon)
        };
        if !item.id.as_str().starts_with("ssh:") || item.kind == kind::GROUP {
            return Vec::new();
        }
        let mut actions = vec![
            ranked("ssh", "Connect with SSH", "\u{f120}", 90),
            Action {
                fields: ["local:Local port:8080", "remote:Remote port:80"]
                    .iter()
                    .filter_map(|text| {
                        let mut parts = text.split(':').map(str::to_string);
                        Some(Field {
                            id: parts.next()?,
                            label: parts.next()?,
                            value: parts.next()?,
                            required: true,
                            ..Field::default()
                        })
                    })
                    .collect(),
                ..ranked("tunnel", "Forward a port", "\u{f0ec}", 60)
            },
            ranked("copy", "Copy the host name", "\u{f0c5}", 40),
        ];
        if item.kind == "service" {
            actions.push(Action {
                confirm: Some(format!(
                    "Restart {}? It is away for some seconds.",
                    item.name
                )),
                stay: true,
                ..ranked(
                    "restart",
                    "Restart",
                    "\u{f021}",
                    if item.is(DOWN) { 95 } else { 80 },
                )
            });
        }
        actions
    }

    fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        let near = near.filter(|item| item.id.as_str().starts_with("ssh:"));
        let field = |id: &str, label: &str, value: String| Field {
            id: id.to_string(),
            label: label.to_string(),
            value,
            required: true,
            ..Field::default()
        };
        near.map(|item| {
            let environment = item.facts.get("environment").unwrap_or(&item.name);
            Action {
                rank: 80,
                stay: true,
                fields: vec![
                    field("host", "SSH alias", String::new()),
                    field("environment", "Environment", environment.clone()),
                ],
                ..Action::new("add", "Host", "\u{f233}")
            }
        })
        .into_iter()
        .collect()
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values, sink: Sink<Step>) {
        let get = |key: &str| {
            values
                .get(key)
                .map(|text| text.trim().to_string())
                .unwrap_or_default()
        };
        let items = Arc::clone(&self.items);
        if action == "add" {
            let new = host(&get("environment"), &get("host"), "home");
            let group = group(&get("environment"));
            return play(&self.later, &["Writing the inventory"], sink, move || {
                let mut items = items.lock().expect("no job panics with the lock");
                let select = Some(new.id.clone());
                let changed = vec![new.id.to_string()];
                if !items.iter().any(|item| item.id == group.id) {
                    items.push(group);
                }
                items.push(new);
                Outcome {
                    say: "The host is in the list".to_string(),
                    select,
                    changed,
                    then: None,
                }
            });
        }
        let Some(item) = item else {
            return sink.done(Err(Problem::new("Select a host first")));
        };
        if action == "restart" {
            let id = item.id.clone();
            let says = ["Stopping", "Starting", "Waiting for the health check"];
            return play(&self.later, &says, sink, move || {
                let mut items = items.lock().expect("no job panics with the lock");
                for item in items.iter_mut().filter(|item| item.id == id) {
                    item.flags.remove(DOWN);
                    item.icon = glyph("\u{f013}");
                    item.about = None;
                    item.changed = Some(NOW);
                }
                Outcome {
                    say: "It runs again".to_string(),
                    changed: vec![id.to_string()],
                    ..Outcome::default()
                }
            });
        }
        let host = item.facts.get("host").cloned().unwrap_or_default();
        let ssh = |args: Vec<String>| Effect::Terminal {
            program: Some("ssh".to_string()),
            args,
            folder: None,
        };
        let then = match action {
            "ssh" => ssh(vec![host]),
            "tunnel" => ssh(vec![
                "-L".to_string(),
                format!("{}:localhost:{}", get("local"), get("remote")),
                host,
            ]),
            "copy" => Effect::Copy(host),
            _ => return sink.done(Err(Problem::new("This action does not fit the item"))),
        };
        sink.put(Step::Finished(Outcome {
            then: Some(then),
            ..Outcome::default()
        }));
        sink.done(Ok(()));
    }

    fn outlook(&self, _: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let get = |key: &str| values.get(key).map_or("", |text| text.trim());
        if action != "add" || get("host").is_empty() {
            return Outlook::default();
        }
        let taken = self
            .items()
            .iter()
            .any(|item| item.id.as_str() == format!("ssh:{}", get("host")));
        Outlook {
            result: format!("{} / {}", get("environment"), get("host")),
            wrong: taken
                .then(|| {
                    (
                        "host".to_string(),
                        "This host is already in the list".to_string(),
                    )
                })
                .into_iter()
                .collect(),
        }
    }
}
