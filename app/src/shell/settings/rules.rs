//! Section: what to hide, move up or mark.

use super::{
    editor::Edit,
    parts::{sign, title, Control, Part, Row},
    Page,
};
use crate::shell::{
    config::entries,
    form::{
        plan::{Pair, Plan, Shape},
        words::count,
    },
};
use gpui::{Context, SharedString, Window};
use navgator_core::{
    config::Rule,
    list::{self, Matches},
};
use serde_json::{json, Map, Value};

/// How far "earlier" moves an item. Opened today counts about as much.
const FAR: i32 = 5;

/// What a rule does, in words.
fn effect(rule: &Rule) -> String {
    let mut all = Vec::new();
    match rule.hide {
        Some(true) => all.push("Hide".to_string()),
        Some(false) => all.push("Show".to_string()),
        None => {}
    }
    match rule.boost {
        Some(boost) if boost > 0 => all.push("Earlier in the list".to_string()),
        Some(boost) if boost < 0 => all.push("Later in the list".to_string()),
        _ => {}
    }
    if !rule.tags.is_empty() {
        all.push(format!("Tag {}", rule.tags.join(", ")));
    }
    if let Some(icon) = &rule.icon {
        all.push(format!("Icon {icon}"));
    }
    match rule.trust_site {
        Some(true) => all.push("Load the website at once".to_string()),
        Some(false) => all.push("Ask before the website loads".to_string()),
        None => {}
    }
    if all.is_empty() {
        all.push("Changes nothing".to_string());
    }
    all.join(" · ")
}

fn glyph(rule: &Rule) -> &'static str {
    match rule {
        Rule {
            hide: Some(true), ..
        } => "\u{f070}",
        Rule { hide: Some(_), .. } => "\u{f06e}",
        Rule { boost: Some(_), .. } => "\u{f0dc}",
        Rule {
            trust_site: Some(_),
            ..
        } => "\u{f0ac}",
        _ => "\u{f02b}",
    }
}

/// "acorn/reef, acorn/tide and 3 more"
pub(super) fn names(found: &Matches) -> String {
    let more = found.count - found.names.len();
    let names = found.names.join(", ");
    match more {
        0 => names,
        more => format!("{names} and {more} more"),
    }
}

impl Page {
    pub(super) fn rules(&self) -> Vec<Part> {
        let config = self.host.config();
        let catalog = self.host.catalog();
        let now = self.host.world().now();
        let mut parts = vec![Part::Title(
            "Your rules".into(),
            "a later one wins over an earlier one".into(),
        )];
        let all = entries(&config, "rules");
        for (at, rule) in config.rules.iter().enumerate() {
            let found = list::rule_matches(&catalog, &rule.when, now, 3);
            let about = match names(&found) {
                names if names.is_empty() => effect(rule),
                names => format!("{} · {names}", effect(rule)),
            };
            let label = match rule.when.as_str() {
                "" => "everything".to_string(),
                when => when.to_string(),
            };
            let (what, was) = (label.clone(), all[at].clone());
            let mut row = Row::new(format!("rule:{at}"), label)
                .entry(was.clone())
                .icon(sign(glyph(rule)))
                .about(about)
                .value(count(found.count, "item"))
                .words("rule filter hide")
                .enter(move |page, window, cx| page.edit_rule(Some(at), window, cx))
                .remove(move |page, _, cx| page.take_out("rules", &was, &what, cx));
            row.code = true;
            row.shift = Some(Self::shift("rules", at, &all));
            parts.push(row.into());
        }
        if config.rules.is_empty() {
            parts.push(Part::Note("Without rules, everything shows.".into()));
        }
        parts.push(
            Row::new("add:rule", "Add a rule")
                .icon(sign("\u{f067}"))
                .about("A search, and what happens to the items that it finds")
                .words("new rule filter hide")
                .control(Control::Button("Add…".into()))
                .enter(|page, window, cx| page.edit_rule(None, window, cx))
                .into(),
        );
        let ideas = list::suggest_rules(&catalog, &config.rules, now);
        if !ideas.is_empty() {
            parts.push(Part::Title("Suggestions".into(), "one click".into()));
        }
        parts.extend(ideas.into_iter().map(|idea| {
            let (label, rule) = (idea.label.clone(), json!(idea.rule));
            Row::new(format!("idea:{}", idea.rule.when), idea.label)
                .icon(sign("\u{f0eb}"))
                .about(names(&idea.hides))
                .value(count(idea.hides.count, "item"))
                .words(format!("suggestion rule {}", idea.rule.when))
                .control(Control::Button("Hide".into()))
                .enter(move |page, _, cx| {
                    page.add(&label, "rules", rule.clone(), cx);
                })
                .into()
        }));
        let hidden = catalog.entries.iter().filter(|entry| entry.hidden).count();
        parts.extend([
            title("Something is missing"),
            Row::new("lookup", "Why does an item not show?")
                .icon(sign("\u{f059}"))
                .about("See what hides it, show it whatever the rules say, or find where it is")
                .value(format!("{hidden} hidden"))
                .words("hidden always show exception missing")
                .control(Control::Button("Find it".into()))
                .enter(|page, window, cx| {
                    let plan = Plan::new("name", "Name of the item", Shape::Text);
                    page.edit(Edit::Lookup, vec![plan], Map::new(), window, cx);
                })
                .into(),
        ]);
        parts
    }

    pub(super) fn edit_rule(
        &mut self,
        at: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let config = self.host.config();
        let rule = at.and_then(|at| config.rules.get(at));
        let mut old = match rule.map(|rule| json!(rule)) {
            Some(Value::Object(old)) => old,
            _ => Map::from_iter([("hide".to_string(), json!(true))]),
        };
        let pair =
            |value: Value, label: &'static str| -> Pair { (value, SharedString::from(label)) };
        let mut places = vec![
            pair(json!(FAR), "Earlier"),
            pair(Value::Null, "As it is"),
            pair(json!(-FAR), "Later"),
        ];
        let boost = old.get("boost").cloned().unwrap_or(Value::Null);
        if !places.iter().any(|(value, _)| *value == boost) {
            // A number from the file stays what it is.
            let label = format!("By {boost}");
            places.insert(0, (boost, label.into()));
        }
        // The file may leave it out; the search field shows it all the same.
        old.entry("when").or_insert_with(|| json!(""));
        let plans = vec![
            Plan::new("when", "Items that this search finds", Shape::Query)
                .hint("As in the search box: is:archived, @acorn, #work, lang:rust, changed:>90d, !is:mine")
                .required(),
            Plan::new(
                "hide",
                "In the list",
                Shape::One(vec![
                    pair(json!(true), "Hide"),
                    pair(Value::Null, "As it is"),
                    pair(json!(false), "Show"),
                ]),
            )
            .hint("A search for the name still finds what is hidden"),
            Plan::new("boost", "Place", Shape::One(places)),
            Plan::new("tags", "Add tags", Shape::List),
            Plan::new("icon", "Icon", Shape::Icon)
                .hint("A sign, an emoji, an address of a picture, or an app such as Xcode.app"),
            Plan::new(
                "trust_site",
                "Website in the preview",
                Shape::One(vec![
                    pair(json!(true), "Load at once"),
                    pair(Value::Null, "As it is"),
                    pair(json!(false), "Ask first"),
                ]),
            ),
        ];
        self.edit(Edit::Rule { at }, plans, old, window, cx);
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
        let found = Matches {
            count: 5,
            names: vec!["reef".to_string(), "tide".to_string()],
        };
        assert_eq!(names(&found), "reef, tide and 3 more");
    }
}
