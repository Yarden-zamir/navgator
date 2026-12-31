//! Servers instead of projects: environments, their hosts and the services on
//! them. One service is down, and a restart brings it back.

use super::{
    data::Shelf,
    dice,
    play::{typed, End, Play},
};
use crate::NOW;
use navgator_core::{
    doc::{Block, Doc, Fact, Link, Row, Span, Tone},
    item::{Icon, Item, ItemId},
    plugin::{values, Batch, Effect, Outcome, Outlook, Scan, Values},
    problem::Problem,
};
use navgator_product::kind;
use serde::Deserialize;
use std::sync::Arc;

const DOWN: &str = "down";
const SERVICE: &str = "\u{f013}";

/// `servers.toml`.
#[derive(Deserialize)]
struct File {
    /// Environment, host, region and its services.
    hosts: Vec<(String, String, String, Vec<String>)>,
    logs: Logs,
}

#[derive(Deserialize)]
struct Logs {
    down: Vec<(String, Tone, String)>,
    up: Vec<(String, Tone, String)>,
}

pub struct Fleet {
    items: Arc<Shelf>,
    logs: Logs,
}

fn group(name: &str) -> Item {
    let icon = match name {
        "production" => "\u{f0c2}",
        "staging" => "\u{f0c3}",
        _ => "\u{f109}",
    };
    let id = ItemId::new(format!("ssh:env/{name}"));
    Item { icon: Icon::glyph(icon), ..Item::new(id, kind::GROUP, name) }
}

fn host(environment: &str, name: &str, region: &str) -> Item {
    let item = Item::new(ItemId::new(format!("ssh:{name}")), "host", name);
    Item {
        parent: Some(group(environment).id),
        prefix: Some(format!("{environment}/")),
        icon: Icon::glyph("\u{f233}"),
        tags: vec![region.to_string()],
        changed: Some(NOW - 600 - dice(&item, 40) as i64 * 7200),
        facts: values([("environment", environment), ("region", region), ("host", name)]),
        ..item
    }
}

fn service(host: &Item, name: &str) -> Item {
    let mut item = Item {
        parent: Some(host.id.clone()),
        icon: Icon::glyph(SERVICE),
        facts: host.facts.clone(),
        changed: host.changed.map(|time| time - 300),
        ..Item::new(ItemId::new(format!("{}/{name}", host.id)), "service", name)
    };
    if host.name == "lantern-3" && name == "queue" {
        item.flags.insert(DOWN.to_string());
        item.icon = Icon::glyph("\u{f071}");
        item.about = Some("Down for 4 minutes".to_string());
        item.changed = Some(NOW - 240);
    }
    item
}

/// A row that leads to an item, in the color of how it is.
fn row(item: Item, bad: bool, about: [&str; 2]) -> Row {
    let row = Row::new("", item.name).about(about[usize::from(bad)]).to(Link::Item(item.id));
    Row { icon: item.icon, ..row }.tone(if bad { Tone::Bad } else { Tone::Good })
}

impl Fleet {
    pub fn load() -> Self {
        let file = toml::from_str::<File>(include_str!("servers.toml"));
        let File { hosts, logs } = file.expect("the servers are valid");
        let items = Shelf::default();
        for (environment, name, region, services) in hosts {
            let host = host(&environment, &name, &region);
            items.put(group(&environment));
            services.iter().for_each(|name| items.put(service(&host, name)));
            items.put(host);
        }
        Self { items: Arc::new(items), logs }
    }

    fn status(&self, item: &Item) -> Doc {
        let down = item.is(DOWN);
        let bars = ["CPU", "Memory", "Disk"].iter().zip(1..).map(|(name, salt)| {
            let used = if down { 0 } else { 8 + (dice(item, 97) * salt * 7) % 78 };
            let tone = match used {
                0..=59 => Tone::Good,
                60..=79 => Tone::Wait,
                _ => Tone::Bad,
            };
            let full = used / 4;
            vec![
                Span::new(format!("{name:<8}"), Tone::Quiet),
                Span::new("█".repeat(full), tone),
                Span::new("░".repeat(25 - full), Tone::Quiet),
                Span::new(format!(" {used:>3} %"), Tone::Plain),
            ]
        });
        let up = match down {
            true => Fact::new("\u{f071}", "down for 4 minutes"),
            false => Fact::new("\u{f00c}", format!("up for {} days", 3 + dice(item, 90))),
        };
        let region = Fact::new("\u{f0ac}", item.fact("region").unwrap_or_default());
        let mut blocks = vec![Block::facts([up, region]), Block::Lines { lines: bars.collect() }];
        let services = self.items.inside(&item.id);
        if !services.is_empty() {
            let row = |one: Item| {
                let down = one.is(DOWN);
                row(one, down, ["running", "down"])
            };
            blocks.push(Block::rows("Services", services.into_iter().map(row)));
        }
        Doc::of(blocks)
    }

    fn hosts(&self, group: &Item) -> Doc {
        let hosts = self.items.inside(&group.id).into_iter().map(|host| {
            let bad = self.items.inside(&host.id).iter().any(|service| service.is(DOWN));
            row(host, bad, ["all good", "a service is down"])
        });
        Doc::of([Block::rows("Hosts", hosts)])
    }

    fn logs(&self, item: &Item) -> Doc {
        let lines = if item.is(DOWN) { &self.logs.down } else { &self.logs.up };
        let lines = lines.iter().map(|(time, tone, text)| {
            vec![Span::new(format!("{time}  "), Tone::Quiet), Span::new(text, *tone)]
        });
        Doc::of([Block::Lines { lines: lines.collect() }])
    }
}

impl Play for Fleet {
    fn scan(&self, scan: &Scan) -> Result<(u32, Vec<Batch>), Problem> {
        let list = || vec![Batch::Put(self.items.items()), Batch::Complete];
        Ok((0, if scan.search.is_none() { list() } else { Vec::new() }))
    }

    fn preview(&self, item: &Item, tab: &str) -> Doc {
        match tab {
            "logs" => self.logs(item),
            _ if item.kind == kind::GROUP => self.hosts(item),
            _ => self.status(item),
        }
    }

    fn run(&self, item: Option<&Item>, action: &str, values: &Values) -> Result<End, Problem> {
        let items = Arc::clone(&self.items);
        if action == "add" {
            let environment = typed(values, "environment");
            let (group, new) =
                (group(environment), host(environment, typed(values, "host"), "home"));
            return Ok(Box::new(move || {
                let id = new.id.clone();
                items.put(group);
                items.put(new);
                Outcome::say("The host is in the list").changed([id.to_string()]).select(id)
            }));
        }
        let item = item.ok_or_else(|| Problem::new("Select a host first"))?;
        if action == "restart" {
            let id = item.id.clone();
            return Ok(Box::new(move || {
                items.change(&id, |item| {
                    item.flags.remove(DOWN);
                    item.icon = Icon::glyph(SERVICE);
                    item.about = None;
                    item.changed = Some(NOW);
                });
                Outcome::say("It runs again").changed([id.to_string()])
            }));
        }
        let host = item.fact("host").unwrap_or_default().to_string();
        let ssh = |args| Effect::Terminal { program: Some("ssh".to_string()), args, folder: None };
        let then = match action {
            "ssh" => ssh(vec![host]),
            "tunnel" => {
                let ends =
                    format!("{}:localhost:{}", typed(values, "local"), typed(values, "remote"));
                ssh(vec!["-L".to_string(), ends, host])
            }
            "copy" => Effect::Copy(host),
            _ => return Err(Problem::new("This action does not fit the item")),
        };
        Ok(Box::new(|| Outcome::default().then(then)))
    }

    fn outlook(&self, _: Option<&Item>, action: &str, values: &Values) -> Outlook {
        let host = typed(values, "host");
        if action != "add" || host.is_empty() {
            return Outlook::default();
        }
        let taken = self.items.get(&ItemId::new(format!("ssh:{host}")));
        let wrong =
            taken.map(|_| ("host".to_string(), "This host is already in the list".to_string()));
        Outlook {
            result: format!("{} / {host}", typed(values, "environment")),
            wrong: wrong.into_iter().collect(),
        }
    }
}
