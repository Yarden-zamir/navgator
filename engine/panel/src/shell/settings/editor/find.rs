//! What can follow in a field, and what the lookup of an item answers.

use super::{Edit, Editor};
use crate::shell::form::{plan::Shape, VALUES};
use gpui::Context;
use navgator_core::{
    catalog::Hidden,
    host::Host,
    item::Item,
    list,
    plugin::{Action, Event, Suggestion, Values, SETTINGS, SOURCE},
    user,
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
    ("\u{e725}", "Branch"),
    ("\u{f07b}", "Folder"),
    ("\u{f135}", "Launch"),
    ("\u{f005}", "Star"),
];

impl Editor {
    pub(super) fn suggest(&mut self, cx: &mut Context<Self>) {
        let turn = self.fields.suggestions.ask(self.fields.active);
        let Some(field) = self.fields.field() else {
            return;
        };
        let text = field.text(cx);
        let cursor = field.input.as_ref().map_or(0, |input| input.read(cx).cursor());
        let cursor = cursor.min(text.len());
        let asked = match &self.edit {
            Edit::Plugin(id) => Some((id.as_str(), SETTINGS)),
            edit => edit.plugin().map(|plugin| (plugin, SOURCE)),
        };
        let all = match (asked, &field.plan.shape) {
            _ if self.edit == Edit::Lookup => {
                self.looked = self.host.catalog();
                self.look_up(&text)
            }
            (_, Shape::Query) => complete(&self.host, &text, cursor),
            (_, Shape::Icon) => signs(&text),
            (Some((plugin, what)), _) if field.plan.suggests => {
                let (later, values) = (self.later.clone(), self.fields.values(cx));
                let answer = move |event| {
                    if let Event::Item(all) = event {
                        later.run(move |this, cx| this.suggested(turn, all, cx));
                    }
                };
                let about = Action::new(what, "", "").of(plugin);
                let cancel = self.host.suggest(None, &about, &field.plan.key, &values, answer);
                self.fields.suggestions.until(cancel);
                return;
            }
            _ if field.plan.inserts => insert(&text, cursor, self.item.as_deref()),
            _ => Vec::new(),
        };
        self.fields.suggestions.hear(turn, all);
    }

    fn suggested(&mut self, turn: u64, mut all: Vec<Suggestion>, cx: &mut Context<Self>) {
        // A source that is there already is no suggestion.
        if let (Some(plugin), Some(field)) = (self.edit.plugin(), self.fields.field()) {
            let config = self.host.config();
            let sources = config.sources.iter().filter(|source| source.plugin == plugin);
            let there = sources.filter_map(|source| source.options.get(&field.plan.key));
            let there = there.collect::<Vec<_>>();
            all.retain(|one| !there.contains(&&json!(one.value)));
        }
        let picks = self.fields.field().filter(|field| field.plan.shape == Shape::Picked);
        let typed = picks.is_some_and(|field| !field.text(cx).is_empty());
        match picks {
            Some(field) => {
                let have = field.value.as_array().cloned().unwrap_or_default();
                all.retain(|one| !have.contains(&json!(one.value)));
            }
            None => all.truncate(SHOWN),
        }
        if self.fields.suggestions.hear(turn, all) && typed {
            // Nothing else can come of the text, so Enter takes the first one.
            self.fields.suggestions.step(1);
            self.fields.show_active();
        }
        cx.notify();
    }

    /// Why an item does not show, or where it is. First what is hidden, since
    /// that is what the user misses. The value is the id, or nothing when no
    /// source brings it.
    fn look_up(&self, text: &str) -> Vec<Suggestion> {
        let text = text.to_lowercase();
        let words = text.split_whitespace().collect::<Vec<_>>();
        let named = self.looked.entries.iter().filter_map(|entry| {
            let name = entry.item.prefix.clone().unwrap_or_default() + &entry.item.name;
            let lower = name.to_lowercase();
            let fits = words.iter().all(|word| lower.contains(word));
            // Without a name, only what is hidden is worth a line.
            (fits && (entry.hidden.is_some() || !words.is_empty())).then_some((entry, name))
        });
        let mut named = named.collect::<Vec<_>>();
        named.sort_by_key(|(entry, _)| entry.hidden.is_none());
        let found = named.into_iter().take(SHOWN).map(|(entry, name)| {
            let id = &entry.item.id;
            let about = match &entry.hidden {
                Some(Hidden::Rule(when)) => format!("the rule {when}"),
                Some(Hidden::ByUser) => "you hid it".to_string(),
                Some(Hidden::Below(above)) => {
                    format!("{} is hidden", self.looked.entries[*above].item.name)
                }
                None => match entry.item.above.last() {
                    Some(above) => format!("it shows, inside {above}"),
                    None => "it shows".to_string(),
                },
            };
            let one = Suggestion::new(id.to_string()).label(name).about(about);
            Suggestion { icon: entry.item.icon.clone(), ..one }
        });
        let mut found = found.collect::<Vec<_>>();
        if found.is_empty() && !words.is_empty() {
            let none = Suggestion::new("").label("No source brings this").about("see the sources");
            found.push(none.icon("\u{f1c0}"));
        }
        found
    }
}

/// Ways to go on with a search. The value is the whole new text.
fn complete(host: &Host, text: &str, cursor: usize) -> Vec<Suggestion> {
    let options = list::complete(&host.catalog(), text, cursor);
    if options.iter().any(|one| one.text == text[one.range.clone()]) {
        return Vec::new();
    }
    let options = options.into_iter().take(SHOWN).map(|one| {
        let mut value = text.to_string();
        value.replace_range(one.range, &one.text);
        // `lang:` waits for its value; anything else is finished.
        if !value.ends_with(':') {
            value.push(' ');
        }
        Suggestion::new(value).label(one.text).about(one.about)
    });
    options.collect()
}

/// The signs whose name fits, or all of them next to one that is there.
fn signs(text: &str) -> Vec<Suggestion> {
    let text = text.trim().to_lowercase();
    let known = text.is_empty() || SIGNS.iter().any(|(sign, _)| *sign == text);
    let fit = SIGNS.iter().filter(|(_, name)| known || name.to_lowercase().contains(&text));
    fit.map(|(sign, name)| Suggestion::new(*sign).label(*name)).collect()
}

/// Values of the item after a `{`, with what they are now.
fn insert(text: &str, cursor: usize, item: Option<&Item>) -> Vec<Suggestion> {
    let before = text.get(..cursor).unwrap_or_default();
    let Some(start) = before.rfind('{').filter(|at| !before[*at..].contains('}')) else {
        return Vec::new();
    };
    let typed = &before[start..];
    let facts = item.into_iter().flat_map(|item| item.facts.keys());
    let facts = facts.filter(|key| *key != "files").map(|key| format!("{{{key}}}"));
    let names = VALUES.iter().map(ToString::to_string).chain(facts);
    let names = names.filter(|name| name.starts_with(typed) && name != typed).take(SHOWN);
    let all = names.map(|name| {
        let value = format!("{}{name}{}", &text[..start], &text[cursor..]);
        let about = user::fill(&name, item, &Values::new()).unwrap_or_default();
        Suggestion::new(value).label(name).about(about)
    });
    all.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::item::ItemId;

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
        assert_eq!(signs(SIGNS[3].0).len(), SIGNS.len(), "to choose another one");
        assert_eq!(signs("term")[0].value, SIGNS[1].0);
        assert!(signs("https://x.dev/a.png").is_empty());
    }
}
