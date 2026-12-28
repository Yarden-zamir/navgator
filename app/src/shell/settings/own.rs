//! Sections: the actions and the previews that the user adds, and which of the
//! previews show.

use super::{
    editor::{self, Edit},
    parts::{act, sign, title, Control, Key, Part, Row},
    Page,
};
use crate::shell::{
    config::{entries, lost},
    form::{
        plan::{on_off, Plan, Shape},
        words::join_words,
    },
};
use gpui::{prelude::*, Context, Window};
use navgator_core::{
    command::Bound,
    config::{self, Config},
    host::Host,
};
use serde_json::{json, Map, Value};

const WHEN: &str = "As in the search box, such as lang:rust or has:package.json. Empty means all.";
/// The keys of an action are in another part of the config.
const KEYS: &str = "#keys";
/// Which of two things an entry does. The form asks; the config shows it by the
/// key that is there.
const DOES: &str = "#does";

fn does(run: &'static str, other: &'static str, name: &'static str) -> Plan {
    let all = vec![(json!("run"), run.into()), (json!(other), name.into())];
    Plan::new(DOES, "What it does", Shape::One(all))
}

fn icon() -> Plan {
    Plan::new("icon", "Icon", Shape::Icon)
        .hint("A sign, an emoji, an address of a picture, or an app such as Zed.app")
}

fn when() -> Plan {
    let label = "Only for items that this search finds";
    Plan::new("when", label, Shape::Query).hint(WHEN)
}

fn program() -> Plan {
    Plan::new("run", "Program and its arguments", Shape::Words)
        .only(DOES, "run")
        .inserts()
}

/// `tries` when there is an item to try it on.
pub(super) fn action_plans(tries: bool) -> Vec<Plan> {
    let mut plans = vec![
        Plan::new("label", "Name", Shape::Text).required(),
        does("Runs a program", "open", "Opens an address"),
        program().hint("Such as open -a Zed {path}. A { offers the values of the item."),
        Plan::new("open", "Address", Shape::Text)
            .only(DOES, "open")
            .inserts()
            .hint("Such as {url}/issues. A { offers the values of the item."),
        Plan::new("terminal", "In a new terminal window", on_off()).only(DOES, "run"),
        when(),
        Plan::new(KEYS, "Keys", Shape::Keys),
        icon(),
        Plan::new("confirm", "Ask this first", Shape::Text)
            .hint("For something that cannot be undone"),
        Plan::new("folder", "Folder to run in", Shape::Text)
            .only(DOES, "run")
            .hint("Empty means {path}"),
        Plan::new("rank", "Rank", Shape::Number)
            .hint("Higher comes first. Without it, yours come first in the order of this list."),
    ];
    if tries {
        plans.push(Plan::new("#try", "Try it", Shape::Press).hint("On the selected item, unsaved"));
    }
    plans
}

fn preview_plans() -> Vec<Plan> {
    vec![
        Plan::new("title", "Name", Shape::Text).required(),
        does("Shows what a program prints", "site", "Shows a website"),
        program().hint("Such as git -C {path} log --oneline -20. Colors and Markdown work."),
        Plan::new("site", "Website", Shape::Text)
            .only(DOES, "site")
            .inserts()
            .hint("Such as https://grafana.local/d/{name}. A { offers the values of the item."),
        when(),
        icon(),
        Plan::new("rank", "Rank", Shape::Number).hint("Higher comes first. The README has 50."),
    ]
}

/// The entry of an action, with its keys and what it does.
pub(super) fn action_values(host: &Host, at: Option<usize>) -> Map<String, Value> {
    let config = host.config();
    let action = at.and_then(|at| config.actions.get(at));
    let mut old = entry(action.map(|one| json!(one)));
    if let Some(action) = action {
        let keymap = config.keymap().unwrap_or_default();
        let chords = keymap.chords(&Bound::Action(action.id.clone()));
        let keys = chords.into_iter().map(|chord| json!(chord.to_string()));
        old.insert(KEYS.to_string(), keys.collect());
        // An address wins, as when it runs.
        old.insert(
            DOES.to_string(),
            json!(if action.open.is_some() { "open" } else { "run" }),
        );
    }
    old
}

/// `lang:rust · code {path}`
fn told(run: &[String], address: Option<&String>, when: &str) -> String {
    let does = address.cloned().unwrap_or_else(|| join_words(run));
    if when.is_empty() {
        does
    } else {
        format!("{when} · {does}")
    }
}

fn entry(value: Option<Value>) -> Map<String, Value> {
    match value {
        Some(Value::Object(old)) => old,
        _ => Map::new(),
    }
}

impl Page {
    pub(super) fn actions(&self) -> Vec<Part> {
        let config = self.host.config();
        let keymap = config.keymap().unwrap_or_default();
        let mut parts = vec![Part::Title(
            "Your actions".into(),
            "they come before those of the plugins".into(),
        )];
        let all = entries(&config, "actions");
        for (at, action) in config.actions.iter().enumerate() {
            let (what, was) = (action.label.clone(), all[at].clone());
            let chords = keymap.chords(&Bound::Action(action.id.clone()));
            let chords = chords.into_iter().cloned();
            let keys = chords.map(|chord| Key {
                chord,
                remove: None,
            });
            let icon = action.icon.as_deref().map(config::icon);
            let mut row = Row::new(format!("action:{at}"), action.label.clone())
                .entry(was.clone())
                .icon(icon.or_else(|| sign("\u{f0e7}")))
                .about(told(&action.run, action.open.as_ref(), &action.when))
                .words("action program")
                .control(Control::Keys(keys.collect()))
                .enter(move |page, window, cx| page.edit_action(Some(at), window, cx))
                .remove(move |page, _, cx| page.take_out("actions", &was, &what, cx));
            row.shift = Some(Self::shift("actions", at, &all));
            parts.push(row.into());
        }
        parts.push(
            Row::new("add:action", "Add an action")
                .icon(sign("\u{f067}"))
                .about("A program or an address, with the values of the selected item")
                .words("new action program command")
                .control(Control::Button("Add…".into()))
                .enter(|page, window, cx| page.edit_action(None, window, cx))
                .into(),
        );
        parts.push(title("Keys for actions"));
        parts.push(
            Row::new("actions.keys", "Keys")
                .icon(sign(super::Section::Keys.icon()))
                .about("Yours and those of the plugins can each have one")
                .control(Control::Button("Show".into()))
                .enter(|page, window, cx| page.open(super::Section::Keys, window, cx))
                .into(),
        );
        parts
    }

    pub fn edit_action(&mut self, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let (host, edits) = (self.host.clone(), self.edits.clone());
        let (item, scroll) = (self.item.clone(), self.scroll.clone());
        let editor = cx.new(|cx| editor::action(host, edits, at, item, scroll, true, window, cx));
        self.hold(editor, window, cx);
    }

    pub(super) fn previews(&mut self) -> Vec<Part> {
        self.look_what_plugins_bring();
        let config = self.host.config();
        let mut parts = vec![title("Your previews")];
        let all = entries(&config, "previews");
        for (at, preview) in config.previews.iter().enumerate() {
            let (what, was) = (preview.title.clone(), all[at].clone());
            let icon = preview.icon.as_deref().map(config::icon);
            let mut row = Row::new(format!("preview:{at}"), preview.title.clone())
                .entry(was.clone())
                .icon(icon.or_else(|| sign("\u{f06e}")))
                .about(told(&preview.run, preview.site.as_ref(), &preview.when))
                .words("preview tab website")
                .enter(move |page, window, cx| page.edit_preview(Some(at), window, cx))
                .remove(move |page, _, cx| page.take_out("previews", &was, &what, cx));
            row.shift = Some(Self::shift("previews", at, &all));
            parts.push(row.into());
        }
        parts.push(
            Row::new("add:preview", "Add a preview")
                .icon(sign("\u{f067}"))
                .about("A website for each item, or what a program prints")
                .words("new preview tab website")
                .control(Control::Button("Add…".into()))
                .enter(|page, window, cx| page.edit_preview(None, window, cx))
                .into(),
        );
        let times = [
            ("Never", "off"),
            ("An hour", "1h"),
            ("A day", "1d"),
            ("A week", "7d"),
        ];
        let now = config.preview.remember.as_str();
        // Another time of the config has a place of its own.
        let own = !times.iter().any(|(_, time)| *time == now);
        let times = times.into_iter().chain(own.then_some((now, now)));
        let times = times.map(|(name, time)| (name.to_string(), time.to_string()));
        let times = times.collect::<Vec<_>>();
        let on = times.iter().position(|(_, time)| time == now).unwrap_or(0);
        let all = times.into_iter().map(|(name, time)| {
            let what = format!("Come back to the same tab: {name}");
            let set = act(move |page, _, cx| page.set(&what, "preview.remember", json!(time), cx));
            (name.into(), set)
        });
        parts.push(
            Row::new("preview.remember", "Come back to the same tab")
                .icon(sign("\u{f1da}"))
                .about("For how long an item shows the preview that you chose last")
                .words("remember preview tab time")
                .control(Control::Choice {
                    all: all.collect(),
                    on,
                })
                .into(),
        );
        for (at, layout) in config.preview.layouts.iter().enumerate() {
            let (what, was) = (format!("Rows for {}", layout.when), layout.clone());
            let rows = layout.rows();
            let about = format!(
                "{} in order, {} in the lower row, {} off",
                rows.top.len(),
                rows.bottom.len(),
                rows.off.len()
            );
            parts.push(
                Row::new(format!("layout:{at}"), what.clone())
                    .icon(sign("\u{f0c9}"))
                    .about(about)
                    .words("preview rows layout")
                    .remove(move |page, _, cx| {
                        let gone = |config: &Config| {
                            let mut left = config.preview.layouts.clone();
                            left.retain(|one| *one != was);
                            if left.len() == config.preview.layouts.len() {
                                return Err(lost());
                            }
                            Ok(json!(left))
                        };
                        let what = format!("{what}: gone");
                        page.adjust(&what, "preview.layouts", gone, cx);
                    })
                    .into(),
            );
        }
        parts.push(Part::Title(
            "Show these".into(),
            "where an item has them. The + beside the tabs puts them in two rows and in order"
                .into(),
        ));
        for info in self.host.plugins() {
            let brings = self.brings.get(&info.id);
            let previews = brings.into_iter().flat_map(|brings| &brings.previews);
            for (key, name) in previews {
                // The user wrote it. To take it away, remove it.
                if info.id == navgator_core::user::ID {
                    continue;
                }
                let on = !config.preview.off.contains(key);
                let name = if name.is_empty() { &info.name } else { name };
                let (key, what) = (key.clone(), name.clone());
                let about = if *name == info.name {
                    info.about.clone()
                } else {
                    info.name.clone()
                };
                let about = match config.preview.rows().is_below(&key) {
                    true => format!("{about}, in the lower row"),
                    false => about,
                };
                let mut row = Row::new(format!("tab:{key}"), name.clone())
                    .icon(info.icon.clone().or_else(|| sign("\u{f06e}")))
                    .about(about)
                    .words("preview tab hide show")
                    .control(Control::Switch {
                        on,
                        turn: act(move |page, _, cx| {
                            let turn = |config: &Config| {
                                let mut off = config.preview.off.clone();
                                off.retain(|have| *have != key);
                                off.extend(on.then(|| key.clone()));
                                Ok(json!(off))
                            };
                            let word = if on { "off" } else { "on" };
                            page.adjust(&format!("{what}: {word}"), "preview.off", turn, cx);
                        }),
                    });
                row.off = !on;
                parts.push(row.into());
            }
        }
        parts
    }

    pub fn edit_preview(&mut self, at: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let config = self.host.config();
        let preview = at.and_then(|at| config.previews.get(at));
        let mut old = entry(preview.map(|one| json!(one)));
        if let Some(preview) = preview {
            old.insert(
                DOES.to_string(),
                json!(if preview.site.is_some() {
                    "site"
                } else {
                    "run"
                }),
            );
        }
        self.edit(Edit::Preview { at }, preview_plans(), old, window, cx);
    }

    /// The plugins answer from memory, but there are many questions. Ask them
    /// when the user wants to see it.
    pub(super) fn look_what_plugins_bring(&mut self) {
        if self.brings.is_empty() {
            self.host.learn_samples();
            self.brings = self.host.brings();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forms_know_every_key_of_the_config() {
        let schema = Config::json_schema();
        for (name, plans) in [
            ("UserAction", action_plans(true)),
            ("UserPreview", preview_plans()),
        ] {
            let all = schema["definitions"][name]["properties"]
                .as_object()
                .expect(name);
            let missing = all
                .keys()
                // The app makes the id from the name.
                .filter(|key| *key != "id" && !plans.iter().any(|plan| plan.key == **key))
                .collect::<Vec<_>>();
            assert!(missing.is_empty(), "{name} has {missing:?} too");
        }
    }
}
