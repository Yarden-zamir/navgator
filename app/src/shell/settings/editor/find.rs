//! What can follow in a field, and what the lookup of an item answers.

use super::{Edit, Editor, News};
use crate::shell::form::{plan::Shape, VALUES};
use gpui::Context;
use navgator_core::{
    host::Host,
    item::{Icon, Item, ItemId},
    list::{self, HiddenReason},
    plugin::{Event, Suggestion},
};
use serde_json::json;

/// Rows in the list below a field that finds items.
const SHOWN: usize = 7;

/// Signs for an action or a preview, by what people look for.
const SIGNS: [(&str, &str); 12] = [
    ("\u{f0e7}", "Bolt"),
    ("\u{f120}", "Terminal"),
    ("\u{f044}", "Editor"),
    ("\u{f08e}", "Open"),
    ("\u{f0ac}", "Web"),
    ("\u{f04b}", "Run"),
    ("\u{f0c3}", "Test"),
    ("\u{f0ad}", "Tool"),
    ("\u{e725}", "Git"),
    ("\u{f07b}", "Folder"),
    ("\u{f135}", "Launch"),
    ("\u{f005}", "Star"),
];

/// What the lookup found, in the order of the suggestions.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Found {
    Hidden(ItemId, String),
    Shown(ItemId),
    /// No source brings it.
    Nowhere,
}

impl Editor {
    pub(super) fn suggest(&mut self, cx: &mut Context<Self>) {
        let active = self.fields.active;
        let turn = self.fields.suggestions.ask(active);
        let Some(field) = self.fields.field() else {
            return;
        };
        let text = field.text(cx);
        let cursor = field
            .input
            .as_ref()
            .map_or(0, |input| input.read(cx).cursor())
            .min(text.len());
        let all = match (&self.edit, &field.plan.shape) {
            (Edit::Lookup, _) => {
                let (found, all) = self.look_up(&text);
                self.found = found;
                all
            }
            (_, Shape::Query) => complete(&self.host, &text, cursor),
            (_, Shape::Icon) => signs(&text),
            (Edit::Source { plugin, .. }, _) if field.plan.suggests => {
                let (send, values) = (self.news.clone(), self.fields.values(cx));
                let key = field.plan.key.clone();
                let cancel = self
                    .host
                    .suggest_source(plugin, &key, &values, move |event| {
                        if let Event::Item(all) = event {
                            // The form may be closed by now.
                            let _ = send.send(News::Suggested(turn, all));
                        }
                    });
                self.fields.suggestions.until(cancel);
                return;
            }
            _ if field.plan.inserts => insert(&text, cursor, self.item.as_deref()),
            _ => Vec::new(),
        };
        self.fields.suggestions.hear(turn, all);
    }

    pub(super) fn suggested(&mut self, turn: u64, mut all: Vec<Suggestion>) {
        // A source that is there already is no suggestion.
        if let (Edit::Source { plugin, .. }, Some(field)) = (&self.edit, self.fields.field()) {
            let config = self.host.config();
            all.retain(|one| {
                !config.sources.iter().any(|source| {
                    source.plugin == *plugin
                        && source.options.get(&field.plan.key) == Some(&json!(one.value))
                })
            });
        }
        all.truncate(SHOWN);
        self.fields.suggestions.hear(turn, all);
    }

    /// Why an item does not show, or where it is. First what is hidden, since
    /// that is what the user misses.
    pub(super) fn look_up(&self, text: &str) -> (Vec<Found>, Vec<Suggestion>) {
        let catalog = self.host.catalog();
        let text = text.trim().to_lowercase();
        let words = text.split_whitespace().collect::<Vec<_>>();
        let named = catalog.entries.iter().filter_map(|entry| {
            let prefix = entry.item.prefix.as_deref().unwrap_or_default();
            let name = format!("{prefix}{}", entry.item.name);
            let lower = name.to_lowercase();
            let fits = words.iter().all(|word| lower.contains(word));
            // Without a name, only what is hidden is worth a line.
            (fits && (entry.hidden || !words.is_empty())).then_some((entry, name))
        });
        let mut named = named.collect::<Vec<_>>();
        named.sort_by_key(|(entry, _)| !entry.hidden);
        named.truncate(SHOWN);
        let (mut found, mut told) = (Vec::new(), Vec::new());
        for (entry, name) in named {
            let id = entry.item.id.clone();
            let about = if entry.hidden {
                match self.host.why_hidden(&id) {
                    Some(HiddenReason::Rule { when, .. }) => format!("the rule {when}"),
                    Some(HiddenReason::UserMark) => "you hid it".to_string(),
                    Some(HiddenReason::Below(above)) => format!("{above} is hidden"),
                    None => String::new(),
                }
            } else {
                match entry.above.last() {
                    Some(above) => format!("it shows, inside {above}"),
                    None => "it shows".to_string(),
                }
            };
            told.push(Suggestion {
                value: id.to_string(),
                label: name.clone(),
                about,
                icon: entry.item.icon.clone(),
            });
            found.push(if entry.hidden {
                Found::Hidden(id, name)
            } else {
                Found::Shown(id)
            });
        }
        if found.is_empty() && !words.is_empty() {
            found.push(Found::Nowhere);
            told.push(Suggestion {
                label: "No source brings this".to_string(),
                about: "see the sources".to_string(),
                icon: Some(Icon::Glyph("\u{f1c0}".to_string())),
                ..Suggestion::default()
            });
        }
        (found, told)
    }
}

/// Ways to go on with a search. The value is the whole new text.
fn complete(host: &Host, text: &str, cursor: usize) -> Vec<Suggestion> {
    let options = list::complete(&host.catalog(), text, cursor);
    let finished = options
        .iter()
        .any(|one| one.text == text[one.range.clone()]);
    if finished {
        return Vec::new();
    }
    let options = options.into_iter().take(SHOWN);
    options
        .map(|one| {
            let mut value = text.to_string();
            value.replace_range(one.range, &one.text);
            // `lang:` waits for its value; anything else is finished.
            if !value.ends_with(':') {
                value.push(' ');
            }
            Suggestion {
                value,
                label: one.text,
                about: one.about,
                icon: None,
            }
        })
        .collect()
}

/// The signs whose name fits, or all of them next to one that is there.
fn signs(text: &str) -> Vec<Suggestion> {
    let text = text.trim().to_lowercase();
    let known = text.is_empty() || SIGNS.iter().any(|(sign, _)| *sign == text);
    let fit = SIGNS
        .iter()
        .filter(|(_, name)| known || name.to_lowercase().contains(&text));
    fit.map(|(sign, name)| Suggestion {
        value: sign.to_string(),
        label: name.to_string(),
        ..Suggestion::default()
    })
    .collect()
}

/// Values of the item after a `{`, with what they are now.
fn insert(text: &str, cursor: usize, item: Option<&Item>) -> Vec<Suggestion> {
    let Some(before) = text.get(..cursor) else {
        return Vec::new();
    };
    let Some(start) = before.rfind('{').filter(|at| !before[*at..].contains('}')) else {
        return Vec::new();
    };
    let typed = &before[start..];
    let facts = item.into_iter().flat_map(|item| item.facts.keys());
    let facts = facts
        .filter(|key| *key != "files")
        .map(|key| format!("{{{key}}}"));
    let names = VALUES.iter().map(ToString::to_string).chain(facts);
    let nothing = navgator_core::plugin::Values::new();
    names
        .filter(|name| name.starts_with(typed) && name != typed)
        .take(SHOWN)
        .map(|name| Suggestion {
            value: format!("{}{name}{}", &text[..start], &text[cursor..]),
            about: navgator_core::user::fill(&name, item, &nothing).unwrap_or_default(),
            label: name,
            icon: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_brace_offers_the_values_of_the_item() {
        let mut item = Item::new(ItemId::path("/c/tide"), "repo", "tide");
        item.path = Some("/c/tide".to_string());
        item.facts.insert("lang".to_string(), "Rust".to_string());
        let text = "code {pa --new";
        let all = insert(text, "code {pa".len(), Some(&item));
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].value, "code {path} --new");
        assert_eq!(all[0].about, "/c/tide");
        let lang = insert("echo {la", 8, Some(&item));
        assert_eq!(lang[0].label, "{lang}");
        assert!(insert("echo {path}", 11, Some(&item)).is_empty());
        assert!(insert("echo", 4, Some(&item)).is_empty());
    }

    #[test]
    fn signs_are_found_by_name() {
        assert_eq!(signs("").len(), SIGNS.len());
        assert_eq!(
            signs(SIGNS[3].0).len(),
            SIGNS.len(),
            "to choose another one"
        );
        assert_eq!(signs("term")[0].value, SIGNS[1].0);
        assert!(signs("https://x.dev/a.png").is_empty());
    }
}
