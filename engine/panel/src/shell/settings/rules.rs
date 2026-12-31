//! Section: what to hide, move up or mark.

use super::{
    editor::Edit,
    parts::{act, edit, Parts, Row},
    Page,
};
use crate::shell::form::words::count;
use navgator_core::{
    config::{change::entries, Rule},
    list::Matches,
};
use serde_json::json;

/// What a rule does, in words.
fn effect(rule: &Rule) -> String {
    let mut all = Vec::new();
    all.extend(rule.hide.map(|hide| if hide { "Hide" } else { "Show" }.to_string()));
    match rule.boost {
        None | Some(0) => {}
        Some(1..) => all.push("Earlier in the list".to_string()),
        Some(_) => all.push("Later in the list".to_string()),
    }
    if !rule.tags.is_empty() {
        all.push(format!("Tag {}", rule.tags.join(", ")));
    }
    all.extend(rule.icon.as_ref().map(|icon| format!("Icon {icon}")));
    all.extend(rule.trust_site.map(|trust| {
        if trust { "Load the website at once" } else { "Ask before the website loads" }.to_string()
    }));
    if all.is_empty() {
        return "Changes nothing".to_string();
    }
    all.join(" · ")
}

fn glyph(rule: &Rule) -> &'static str {
    match rule {
        Rule { hide: Some(true), .. } => "\u{f070}",
        Rule { hide: Some(_), .. } => "\u{f06e}",
        Rule { boost: Some(_), .. } => "\u{f0dc}",
        Rule { trust_site: Some(_), .. } => "\u{f0ac}",
        _ => "\u{f02b}",
    }
}

/// "acorn/reef, acorn/tide and 3 more"
pub(super) fn names(found: &Matches) -> String {
    let names = found.names.join(", ");
    match found.count - found.names.len() {
        0 => names,
        more => format!("{names} and {more} more"),
    }
}

impl Page {
    pub(super) fn rules(&mut self, parts: &mut Parts) {
        let config = self.host.config();
        let catalog = self.host.catalog();
        self.count_rules(&catalog, &config);
        let counts = &self.known.borrow().counts;
        parts.title("Your rules", "a later one wins over an earlier one");
        for (at, (rule, entry)) in config.rules.iter().zip(entries(&config, "rules")).enumerate() {
            // A new rule has its count in a moment.
            let found = counts.found.get(rule.when.text());
            let mut about = effect(rule);
            if let Some(found) = found.filter(|found| found.count > 0) {
                about = format!("{about} · {}", names(found));
            }
            let label = if rule.when.is_empty() { "everything" } else { rule.when.text() };
            let row = Row::entry("rules", at, &entry, label.to_string())
                .sign(glyph(rule))
                .about(about)
                .value(found.map_or_else(String::new, |found| count(found.count, "item")))
                .words("rule filter hide");
            parts.row(Row { code: true, loading: found.is_none(), ..row });
        }
        if config.rules.is_empty() {
            parts.note("Without rules, everything shows.");
        }
        let new = Edit::New("rules", json!({ "when": "", "hide": true }));
        parts.row(
            Row::new("add:rule", "Add a rule")
                .sign("\u{f067}")
                .about("A search, and what happens to the items that it finds (same language as the search box)")
                .words("new rule filter hide")
                .button("Add…", edit(new)),
        );
        // One that the user took is no idea any more, whatever was counted.
        let taken = |when: &str| config.rules.iter().any(|rule| rule.when.text().trim() == when);
        let ideas = counts.ideas.iter().filter(|idea| !taken(idea.rule.when.text())).map(|idea| {
            let (what, rule) = (idea.label.clone(), json!(idea.rule));
            Row::new(format!("idea:{}", idea.rule.when), idea.label.clone())
                .sign("\u{f0eb}")
                .about(names(&idea.hides))
                .value(count(idea.hides.count, "item"))
                .words(format!("suggestion rule {}", idea.rule.when))
                .button(
                    "Hide",
                    act(move |page, cx| {
                        page.add(&what, "rules", &rule, cx);
                    }),
                )
        });
        parts.group("Suggestions", "one click", ideas);
        let hidden = catalog.entries.iter().filter(|entry| entry.hidden.is_some()).count();
        parts.title("Something is missing", "");
        parts.row(
            Row::new("lookup", "Why does an item not show?")
                .sign("\u{f059}")
                .about("See what hides it, show it whatever the rules say, or find where it is")
                .value(format!("{hidden} hidden"))
                .words("hidden always show exception missing")
                .button("Find it", edit(Edit::Lookup)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_says_what_it_does() {
        let rule = Rule {
            hide: Some(true),
            boost: Some(-2),
            tags: vec!["old".to_string()],
            ..Rule::default()
        };
        assert_eq!(effect(&rule), "Hide · Later in the list · Tag old");
        assert_eq!(effect(&Rule::default()), "Changes nothing");
        let found = Matches { count: 5, names: vec!["reef".to_string(), "tide".to_string()] };
        assert_eq!(names(&found), "reef, tide and 3 more");
    }
}
