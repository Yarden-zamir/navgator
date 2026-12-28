//! Section: where the items come from.

use super::{
    editor::Edit,
    parts::{act, sign, title, Control, Part, Row},
    News, Page,
};
use crate::shell::{
    config::{entries, Now},
    form::{
        plan::{Plan, Shape},
        schema::plans,
        words::join_list,
    },
};
use gpui::{Context, SharedString, Window};
use navgator_core::{
    config::Source,
    plugin::{Event, Info, Suggestion, Values},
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
    texts
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn name_plan(plugin: &str) -> Plan {
    let mut plan =
        Plan::new("name", "Name", Shape::Text).hint("For the list and for searches, as in in:name");
    plan.default = json!(plugin);
    plan
}

impl Page {
    fn info(&self, id: &str) -> Option<Info> {
        self.host.plugins().find(|info| info.id == id)
    }

    pub(super) fn sources(&mut self) -> Vec<Part> {
        self.ask_for_offers();
        let config = self.host.config();
        let catalog = self.host.catalog();
        let mut live = catalog.sources.iter();
        let mut parts = vec![title("Your sources")];
        let all = entries(&config, "sources");
        for (at, source) in config.sources.iter().enumerate() {
            // The states come in the order of the entries that are on.
            let status = (!source.off).then(|| live.next()).flatten();
            let status = status.filter(|status| status.plugin == source.plugin);
            parts.push(self.source_row(at, source, &all, status).into());
        }
        if config.sources.is_empty() {
            parts.push(Part::Note(
                "Nothing brings items now. Add a source below.".into(),
            ));
        }
        let offers = self.offers.iter().filter(|offer| !self.has(offer));
        let offers = offers.map(|offer| {
            let (plugin, field) = (offer.plugin.clone(), offer.field.clone());
            let value = offer.one.value.clone();
            Row::new(format!("offer:{plugin}:{value}"), value.clone())
                .icon(offer.one.icon.clone())
                .about(offer.one.about.clone())
                .words("add new found folder")
                .control(Control::Button("Add".into()))
                .enter(move |page, _, cx| {
                    let source = json!({ "plugin": plugin, field.clone(): value });
                    let what = format!("Add {value}");
                    if let Some(at) = page.add(&what, "sources", source, cx) {
                        page.select(&format!("source:{at}"), cx);
                    }
                })
                .into()
        });
        let offers = offers.collect::<Vec<Part>>();
        if !offers.is_empty() {
            parts.push(Part::Title(
                "Found on this Mac".into(),
                "folders that hold repos".into(),
            ));
            parts.extend(offers);
        }
        parts.push(title("Add a source"));
        let plugins = self.host.plugins().filter(|info| info.source.is_some());
        parts.extend(plugins.map(|info| {
            let id = info.id.clone();
            Row::new(format!("add:{id}"), info.name)
                .icon(info.icon.or_else(|| sign("\u{f1c0}")))
                .about(info.about)
                .words("add new plugin")
                .control(Control::Button("Add…".into()))
                .enter(move |page, window, cx| page.edit_source(None, &id, window, cx))
                .into()
        }));
        parts
    }

    fn source_row(
        &self,
        at: usize,
        source: &Source,
        all: &[Value],
        status: Option<&navgator_core::catalog::Status>,
    ) -> Row {
        let info = self.info(&source.plugin);
        let plugin = info
            .as_ref()
            .map_or_else(|| source.plugin.clone(), |info| info.name.clone());
        let mut about = told(&source.options);
        if about.is_empty() && source.name.is_none() {
            about = info
                .as_ref()
                .map(|info| info.about.clone())
                .unwrap_or_default();
        } else if source.name.is_some() {
            about = [plugin.clone(), about]
                .into_iter()
                .filter(|text| !text.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
        }
        let name = source.name.clone().unwrap_or_else(|| plugin.clone());
        let value: SharedString = match status {
            _ if source.off => "off".into(),
            Some(status) if status.items == 1 => "1 item".into(),
            Some(status) if status.items > 0 || !status.loading => {
                format!("{} items", status.items).into()
            }
            _ => "".into(),
        };
        let (id, off, what) = (source.plugin.clone(), source.off, name.clone());
        let (turned, was, gone) = (name.clone(), all[at].clone(), all[at].clone());
        let mut row = Row::new(format!("source:{at}"), name)
            .entry(all[at].clone())
            .icon(info.and_then(|info| info.icon).or_else(|| sign("\u{f1c0}")))
            .about(about)
            .value(value)
            .words(format!("source {}", source.plugin))
            .control(Control::Switch {
                on: !off,
                turn: act(move |page, _, cx| {
                    let what = format!("{turned}: {}", if off { "on" } else { "off" });
                    let set = |now: &mut Now| {
                        let at = now.find("sources", &was)?;
                        if let Some(entry) = now.list("sources")?[at].as_object_mut() {
                            if off {
                                entry.remove("off");
                            } else {
                                entry.insert("off".to_string(), json!(true));
                            }
                        }
                        Ok(at)
                    };
                    if let Some(at) = page.change(&what, set, cx) {
                        page.select(&format!("source:{at}"), cx);
                    }
                }),
            })
            .enter(move |page, window, cx| page.edit_source(Some(at), &id, window, cx))
            .remove(move |page, _, cx| page.take_out("sources", &gone, &what, cx));
        row.off = off;
        row.shift = Some(Self::shift("sources", at, all));
        if let Some(status) = status {
            row.loading = status.loading;
            row.problem = status.problem.clone();
        }
        row
    }

    /// `at` is the place of the entry to change, `None` makes a new one.
    pub(super) fn edit_source(
        &mut self,
        at: Option<usize>,
        plugin: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = self.host.config();
        let entry = at.and_then(|at| config.sources.get(at));
        let old = match entry.map(serde_json::to_value) {
            Some(Ok(Value::Object(old))) => old,
            _ => Map::from_iter([("plugin".to_string(), json!(plugin))]),
        };
        let schema = self.info(plugin).and_then(|info| info.source);
        let mut plans = plans(&schema.unwrap_or_default());
        plans.push(name_plan(plugin));
        let edit = Edit::Source {
            plugin: plugin.to_string(),
            at,
        };
        self.edit(edit, plans, old, window, cx);
    }

    // -------------------------------------------------------------- offers

    /// Ask the plugins once for sources that the user may want. They come
    /// later, as they are found.
    fn ask_for_offers(&mut self) {
        if self.asked {
            return;
        }
        self.asked = true;
        for info in self.host.plugins() {
            let plans = plans(&info.source.unwrap_or_default());
            // With one value it must be complete.
            let mut needed = plans.into_iter().filter(|plan| plan.required);
            let (Some(plan), None) = (needed.next(), needed.next()) else {
                continue;
            };
            if !plan.suggests {
                continue;
            }
            let (send, plugin, field) = (self.news.clone(), info.id.clone(), plan.key.clone());
            self.host
                .suggest_source(&info.id, &plan.key, &Values::new(), move |event| {
                    let Event::Item(all) = event else { return };
                    for one in all {
                        // The page may be closed by now.
                        let _ = send.send(News::Place(Offer {
                            plugin: plugin.clone(),
                            field: field.clone(),
                            one,
                        }));
                    }
                });
        }
    }

    /// A source has this already, or something around it.
    fn has(&self, offer: &Offer) -> bool {
        let world = self.host.world();
        let config = self.host.config();
        let mut sources = config.sources.iter();
        sources.any(|source| {
            let value = source.options.get(&offer.field).and_then(Value::as_str);
            source.plugin == offer.plugin
                && value.is_some_and(|value| {
                    let value = world.show_path(value);
                    let value = value.trim_end_matches('/');
                    let rest = offer.one.value.strip_prefix(value);
                    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
                })
        })
    }
}
