//! Section: where the items come from.

use super::{
    editor::Edit,
    parts::{act, edit, entry_key, Group, Parts, Row},
    Page,
};
use crate::shell::form::{
    schema::plans,
    words::{count, join_list},
};
use gpui::Context;
use navgator_core::{
    catalog::Status,
    config::{
        change::{entries, Now},
        Source,
    },
    plugin::{Event, Suggestion, Values},
};
use serde_json::{json, Map, Value};

/// A source that a plugin found by itself, such as a folder with repos.
pub struct Offer {
    plugin: String,
    field: String,
    one: Suggestion,
}

/// The options of a source in a few words: `~/code · 3`.
fn told(options: &Map<String, Value>) -> String {
    let texts = options.values().map(|value| match value {
        Value::Array(all) => {
            let all = all.iter().filter_map(Value::as_str).map(str::to_string);
            join_list(&all.collect::<Vec<_>>())
        }
        Value::String(text) => text.clone(),
        other => other.to_string(),
    });
    texts.filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" · ")
}

impl Page {
    pub(super) fn sources(&mut self, parts: &mut Parts) {
        if self.offers.is_none() {
            self.ask_for_offers();
        }
        let config = self.host.config();
        let catalog = self.host.catalog();
        let mut live = catalog.sources.iter();
        parts.title("Your sources", "");
        let all = config.sources.iter().zip(entries(&config, "sources"));
        for (at, (source, entry)) in all.enumerate() {
            // The states come in the order of the entries that are on.
            let status = (!source.off).then(|| live.next()).flatten();
            let status = status.filter(|status| status.plugin == source.plugin);
            parts.row(self.source_row(at, source, entry, status));
        }
        if config.sources.is_empty() {
            parts.note("Nothing brings items now. Add a source below.");
        }
        let offers = self.offers.iter().flatten().filter(|offer| !self.has(offer));
        let offers = offers.map(|offer| {
            let value = offer.one.value.clone();
            let (what, field) = (format!("Add {value}"), offer.field.clone());
            let source = json!({ "plugin": offer.plugin, field: value });
            Row::new(format!("offer:{}:{value}", offer.plugin), value)
                .icon(offer.one.icon.clone())
                .about(offer.one.about.clone())
                .words("add new found folder")
                .button("Add", act(move |page, cx| page.add_source(&what, &source, cx)))
        });
        parts.group("Found on this Mac", "places that a plugin knows", offers);
        let new = self.host.plugins().filter(|info| info.source.is_some()).map(|info| {
            let asks = !plans(&info.source.unwrap_or_default()).is_empty();
            let row = Row::new(format!("add:{}", info.id), info.name.clone())
                .sign("\u{f1c0}")
                .icon(info.icon)
                .about(info.about)
                .words("add new plugin");
            if asks {
                return row.button("Add…", edit(Edit::source(&info.id)));
            }
            // There is nothing to ask, and its name can change later.
            let (what, source) = (format!("Add {}", info.name), json!({ "plugin": info.id }));
            row.button("Add", act(move |page, cx| page.add_source(&what, &source, cx)))
        });
        let new = new.collect::<Vec<_>>();
        let group = Group {
            key: "fold:new-sources".into(),
            title: "Add a source",
            note: "",
            holds: count(new.len(), "plugin"),
            open: true,
        };
        parts.fold(group, new);
    }

    fn source_row(&self, at: usize, source: &Source, was: Value, status: Option<&Status>) -> Row {
        let info = self.host.plugins().find(|info| info.id == source.plugin).unwrap_or_default();
        let plugin = if info.name.is_empty() { source.plugin.clone() } else { info.name };
        let options = told(&source.options);
        let ours = source.name.is_none() && options.is_empty();
        let about = match &source.name {
            None if ours => info.about,
            Some(_) if !options.is_empty() => format!("{plugin} · {options}"),
            Some(_) => plugin.clone(),
            None => options,
        };
        let value = match status {
            _ if source.off => "off".to_string(),
            Some(status) if status.items > 0 || !status.loading => count(status.items, "item"),
            _ => String::new(),
        };
        let name = source.name.clone().unwrap_or(plugin);
        let off = source.off;
        let what = format!("{name}: {}", if off { "on" } else { "off" });
        let row = Row::entry("sources", at, &was, name);
        let turn = act(move |page, cx| {
            let set = |now: &mut Now| {
                let at = now.find("sources", &was)?;
                if let Some(entry) = now.list("sources")?[at].as_object_mut() {
                    match off {
                        true => entry.remove("off"),
                        false => entry.insert("off".to_string(), json!(true)),
                    };
                }
                Ok(at)
            };
            page.change_entry(&what, "sources", set, cx);
        });
        let row = row
            .sign("\u{f1c0}")
            .icon(info.icon)
            .about(about)
            .value(value)
            .words(format!("source {}", source.plugin))
            .switch(!off, turn);
        Row {
            off,
            ours,
            loading: status.is_some_and(|status| status.loading),
            problem: status.and_then(|status| status.problem.clone()),
            ..row
        }
    }

    fn add_source(&mut self, what: &str, source: &Value, cx: &mut Context<Self>) {
        if let Some(at) = self.add(what, "sources", source, cx) {
            self.select(&entry_key("sources", at), cx);
        }
    }

    // -------------------------------------------------------------- offers

    /// Ask the plugins once for sources that the user may want. They come
    /// later, as they are found.
    fn ask_for_offers(&mut self) {
        self.offers = Some(Vec::new());
        for info in self.host.plugins() {
            // With one value it must be complete.
            let mut needed = plans(&info.source.unwrap_or_default());
            needed.retain(|plan| plan.required);
            let [plan] = &needed[..] else { continue };
            if !plan.suggests {
                continue;
            }
            let (later, plugin, field) = (self.later.clone(), info.id.clone(), plan.key.clone());
            self.host.suggest_source(&info.id, &plan.key, &Values::new(), move |event| {
                let Event::Item(all) = event else { return };
                let (plugin, field) = (plugin.clone(), field.clone());
                later.run(move |page, cx: &mut Context<Self>| {
                    let all = all.into_iter().map(|one| Offer {
                        plugin: plugin.clone(),
                        field: field.clone(),
                        one,
                    });
                    page.offers.get_or_insert_default().extend(all);
                    page.refresh(cx);
                });
            });
        }
    }

    /// A source has this already, or something around it.
    fn has(&self, offer: &Offer) -> bool {
        let world = self.host.world();
        self.host.config().sources.iter().any(|source| {
            let value = source.options.get(&offer.field).and_then(Value::as_str);
            source.plugin == offer.plugin
                && value.is_some_and(|value| {
                    let value = world.show_path(value);
                    let rest = offer.one.value.strip_prefix(value.trim_end_matches('/'));
                    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                })
        })
    }
}
