//! What can follow in a field, and what the lookup of an item answers.

use super::{Edit, Editor};
use crate::shell::form::{plan::Shape, words::count, VALUES};
use gpui::Context;
use navgator_core::{
    catalog::Hidden,
    host::Host,
    item::Item,
    list,
    plugin::{Action, Event, Suggestion, Values, SETTINGS, SOURCE},
    query, user,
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
            (_, Shape::Query) => {
                let asks = (self.host.catalog().version, text, cursor);
                match &self.follows {
                    Some((had, all)) if *had == asks => all.clone(),
                    _ => {
                        let all = complete(&self.host, &asks.1, cursor);
                        self.follows = Some((asks, all.clone()));
                        all
                    }
                }
            }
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

/// Ways to go on with a search: what it can ask about, then the values that
/// there are. The value is the whole new text.
fn complete(host: &Host, text: &str, cursor: usize) -> Vec<Suggestion> {
    let (catalog, now) = (host.catalog(), host.world().now());
    let (before, after) = text.split_at(text.floor_char_boundary(cursor));
    let options = list::complete(&catalog, text, cursor);
    let whole = options.iter().any(|one| one.text == text[one.range.clone()]);
    let begins = matches!(before.rsplit(' ').next(), None | Some("" | "!"));
    if whole || begins {
        let gap = if begins { "" } else { " " };
        let to = |more: &str| format!("{before}{gap}{more}{after}");
        let all = list::starts(&catalog).into_iter();
        let all = all.map(|one| Suggestion::new(to(&one.text)).label(one.name).about(one.such));
        let not = (!before.ends_with('!')).then(|| {
            Suggestion::new(to("!")).label("Not…").about("what the next one says does not fit")
        });
        return all.chain(not).collect();
    }
    let options = options.into_iter().map(|one| {
        let mut value = text.to_string();
        value.replace_range(one.range, &format!("{} ", one.text));
        let told = query::told(&one.text).pop().map_or_else(|| one.text.clone(), |(_, told)| told);
        // No item says such a time, so they are counted.
        let about = if told == one.about {
            let fits = list::rule_matches(&catalog, &one.text.as_str().into(), now, 0);
            count(fits.count, "item")
        } else {
            one.about
        };
        Suggestion::new(value).label(told).about(about)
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
    fn a_sign_and_a_value_of_the_item_are_offered() {
        let found = ["", SIGNS[3].0, "term", "https://x.dev/a.png"].map(|text| signs(text).len());
        assert_eq!(found, [SIGNS.len(), SIGNS.len(), 1, 0], "one that is there leads to another");
        let mut item = Item::new(ItemId::path("/c/tide"), "repo", "tide");
        item.path = Some("/c/tide".to_string());
        let all = insert("code {pa --new", "code {pa".len(), Some(&item));
        assert_eq!((&*all[0].value, &*all[0].about), ("code {path} --new", "/c/tide"));
        assert_eq!(all.len(), 1, "only what fits");
        item.facts = [("files", "x"), ("lang", "Rust")].map(|(a, b)| (a.into(), b.into())).into();
        let all = insert("{", 1, Some(&item));
        assert_eq!(all.last().map(|one| &*one.label), Some("{lang}"));
        assert!(insert("echo {path}", 11, Some(&item)).is_empty());
    }
}
