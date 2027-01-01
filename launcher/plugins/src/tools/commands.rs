//! Commands and links of the user, each with a name. One with `{query}` takes
//! what was typed.

use super::{item, unknown, COMMAND, COMMAND_SIGN};
use navgator_core::{
    config,
    item::{Icon, Item, Tier},
    plugin::{self, Action, Batch, Effect, Info, Kind, Plugin, Scan, Sink, Step, Values},
    problem::Problem,
    sync::Held,
    words::for_shell,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::Mutex;

const ID: &str = "commands";
const QUERY: &str = "{query}";

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Own {
    name: String,
    /// An address to open. {query} is what you typed
    open: Option<String>,
    /// A line for the shell. {query} is what you typed, as one word
    run: Option<String>,
    /// Run it in a terminal window
    terminal: bool,
    /// Ask this first
    confirm: Option<String>,
    /// With this word before the text, it comes first, such as g
    key: Option<String>,
    /// A glyph, an emoji, a file, an address or an app
    icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    list: Vec<Own>,
}

impl Default for Settings {
    fn default() -> Self {
        let google = Own {
            name: "Search with Google".to_string(),
            open: Some(format!("https://www.google.com/search?q={QUERY}")),
            key: Some("g".to_string()),
            icon: Some("https://www.google.com/favicon.ico".to_string()),
            ..Own::default()
        };
        Self { list: vec![google] }
    }
}

impl Own {
    fn takes_a_text(&self) -> bool {
        [&self.open, &self.run].into_iter().flatten().any(|text| text.contains(QUERY))
    }

    fn item(&self, query: Option<&str>) -> Item {
        let id = format!("command:{}:{}", self.name, query.unwrap_or_default());
        let mut item = item(id, COMMAND, &self.name, COMMAND_SIGN);
        item.tier = Tier::Here;
        if let Some(icon) = &self.icon {
            item.icon = Some(config::icon(icon));
        } else if self.open.is_some() {
            item.icon = Icon::glyph("\u{f0ac}");
        }
        // The name would find itself by what was typed.
        item.about = query.map(str::to_string);
        item.about = item.about.or_else(|| self.open.clone()).or_else(|| self.run.clone());
        item.add_fact("command", self.name.clone());
        if let Some(query) = query {
            item.add_fact("query", query);
        }
        item
    }

    fn effect(&self, query: &str) -> Result<Effect, Problem> {
        if let Some(open) = &self.open {
            let encoded =
                url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
            return Ok(Effect::OpenUrl(open.replace(QUERY, &encoded)));
        }
        let line = self.run.as_ref().ok_or_else(|| {
            Problem::new(format!("{} does nothing yet", self.name))
                .because("Give it an `open` or a `run` in [plugins.commands]")
        })?;
        // Typed text is one word for the shell, whatever is in it.
        let word = for_shell(query);
        let args = vec!["-lc".to_string(), line.replace(QUERY, &word)];
        let program = "/bin/zsh".to_string();
        Ok(match self.terminal {
            true => Effect::Terminal { program: Some(program), args, folder: None },
            false => Effect::Launch { program, args, folder: None },
        })
    }
}

#[derive(Default)]
pub struct Commands {
    settings: Mutex<Settings>,
}

impl Commands {
    fn own(&self, item: &Item) -> Option<Own> {
        let name = item.fact("command")?;
        self.settings.held().list.iter().find(|own| own.name == name).cloned()
    }

    fn find(&self, text: &str) -> Vec<Item> {
        // As it was typed, with all its signs, but without a filter.
        let words = text.split_whitespace().filter(|word| *word != "in:commands");
        let words = words.collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            return Vec::new();
        }
        let list = self.settings.held().list.clone();
        let mut items = Vec::new();
        for own in list.iter().filter(|own| own.takes_a_text()) {
            let after = |start: &str| {
                let (typed, rest) = words.split_at_checked(start.len())?;
                let rest = rest.strip_prefix(' ').map(str::trim);
                rest.filter(|rest| typed.eq_ignore_ascii_case(start) && !rest.is_empty())
            };
            let asked = own.key.as_deref().and_then(after).or_else(|| after(&own.name));
            // A link takes any text. A program runs only when it was meant.
            if asked.is_none() && own.open.is_none() {
                continue;
            }
            let mut item = own.item(Some(asked.unwrap_or(&words)));
            // It fits whatever was typed, and comes after all that has the
            // words by itself.
            item.add_fact("holds", text);
            item.tier = if asked.is_some() { Tier::Here } else { Tier::Others };
            items.push(item);
        }
        items
    }
}

impl Plugin for Commands {
    fn info(&self) -> Info {
        // No form can hold a list of these. The docs show how to write one.
        Info::new(ID, "Commands and links", Icon::glyph(COMMAND_SIGN))
            .about("Your own commands (/bin/zsh -lc) and links by name, also with what you typed. They stand in [plugins.commands] of the config")
            .brings([Kind::new(COMMAND, "Command", COMMAND_SIGN)])
            .near()
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        *self.settings.held() = plugin::settings(ID, settings)?;
        Ok(())
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let all = self.settings.held().list.clone();
        let plain = all.iter().filter(|own| !own.takes_a_text());
        sink.list(Ok(plain.map(|own| own.item(None)).collect()));
    }

    fn search(&self, _: &Scan, text: &str, sink: Sink<Batch>) {
        sink.end(Ok(Batch::Put(self.find(text))));
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        let Some(own) = self.own(item) else { return Vec::new() };
        let (label, sign) = match own.open {
            Some(_) => ("Open it", "\u{f08e}"),
            None => ("Run it", "\u{f04b}"),
        };
        vec![Action { confirm: own.confirm, ..Action::new("run", label, sign).rank(1000) }]
    }

    fn run(&self, item: Option<&Item>, _: &str, _: &Values, sink: Sink<Step>) {
        let own = item.and_then(|item| Some((self.own(item)?, item.fact("query"))));
        let effect = own.ok_or_else(unknown);
        let effect = effect.and_then(|(own, query)| own.effect(query.unwrap_or_default()));
        sink.finish(effect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{brings, runs};
    use serde_json::json;

    // spec: docs/specs/forms.md#7
    // spec: docs/specs/strangers.md#7
    #[test]
    fn typed_text_stays_one_word() {
        let commands = Commands::default();
        let list = json!({ "list": [
            { "name": "VPN on", "run": "vpn up", "confirm": "Now?" },
            { "name": "Moon", "open": "https://moon.example/?q={query}", "key": "m" },
            { "name": "Say", "run": "say {query}", "terminal": true },
        ]});
        commands.configure(&list).expect("valid");
        let does = |items: Vec<Item>| {
            let one = |item: &Item| match runs(&commands, Some(item), "run").expect("known").then {
                Some(Effect::OpenUrl(url)) => url,
                Some(Effect::Launch { args, .. }) => args[1].clone(),
                Some(Effect::Terminal { args, .. }) => format!("terminal {}", args[1]),
                other => panic!("{other:?}"),
            };
            items.iter().map(one).collect::<Vec<_>>()
        };
        for (text, found) in [
            // A program waits for its name.
            ("m high tide & more", &["https://moon.example/?q=high+tide+%26+more"][..]),
            ("in:commands", &[]),
            (
                "Say it's; rm -rf /",
                &[
                    "https://moon.example/?q=Say+it%27s%3B+rm+-rf+%2F",
                    r"terminal say 'it'\''s; rm -rf /'",
                ],
            ),
        ] {
            assert_eq!(does(brings(&commands, Some(text))), found, "{text}");
        }
        let moon = &brings(&commands, Some("m high tide"))[0];
        assert_eq!((moon.tier, moon.about.as_deref()), (Tier::Here, Some("high tide")));
        assert_eq!(brings(&commands, Some("tide"))[0].tier, Tier::Others);
        let vpn = brings(&commands, None);
        assert_eq!(commands.actions(&vpn[0])[0].confirm.as_deref(), Some("Now?"));
        assert_eq!(does(vpn), ["vpn up"]);
        assert!(commands.configure(&json!({ "lits": [] })).is_err());
    }
}
