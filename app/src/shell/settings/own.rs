//! Sections: the actions and the previews that the user adds, and which of the
//! previews show.

use super::{
    editor::Edit,
    fields::{on_off, Plan, Shape},
    parts::{act, sign, title, Control, Key, Part, Row},
    words::join_words,
    Page,
};
use gpui::{Context, Window};
use navgator_core::{command::Bound, config};
use serde_json::{json, Map, Value};

const WHEN: &str = "As in the search box, such as lang:rust or has:package.json. Empty means all.";
const VALUES: &str = "{path}, {name}, {url}, {site}, {id} and any fact stand for those of the item";

fn action_plans() -> Vec<Plan> {
    vec![
        Plan::new("label", "Name", Shape::Text).required(),
        Plan::new("run", "Program and its arguments", Shape::Words)
            .hint(format!("Such as open -a Zed {{path}}. {VALUES}.")),
        Plan::new("terminal", "In a new terminal window", on_off()),
        Plan::new("open", "Or open an address", Shape::Text).hint("Such as {url}/issues"),
        Plan::new(
            "when",
            "Only for items that this search finds",
            Shape::Query,
        )
        .hint(WHEN),
        Plan::new("icon", "Icon", Shape::Text)
            .hint("A sign, an emoji, an address of a picture, or an app such as Zed.app"),
        Plan::new("confirm", "Ask this first", Shape::Text)
            .hint("For something that cannot be undone"),
        Plan::new("folder", "Folder to run in", Shape::Text).hint("Empty means {path}"),
        Plan::new("rank", "Rank", Shape::Number)
            .hint("Higher comes first. Without it, yours come first in the order of this list."),
    ]
}

fn preview_plans() -> Vec<Plan> {
    vec![
        Plan::new("title", "Name", Shape::Text).required(),
        Plan::new("site", "Show this website", Shape::Text).hint(format!(
            "Such as https://grafana.local/d/{{name}}. {VALUES}."
        )),
        Plan::new("run", "Or show what a program prints", Shape::Words)
            .hint("Such as git -C {path} log --oneline -20. Colors and Markdown work."),
        Plan::new(
            "when",
            "Only for items that this search finds",
            Shape::Query,
        )
        .hint(WHEN),
        Plan::new("icon", "Icon", Shape::Text)
            .hint("A sign, an emoji, an address of a picture, or an app"),
        Plan::new("rank", "Rank", Shape::Number).hint("Higher comes first. The README has 50."),
    ]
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
        for (at, action) in config.actions.iter().enumerate() {
            let what = action.label.clone();
            let chords = keymap.chords(&Bound::Action(action.id.clone()));
            let chords = chords.into_iter().cloned();
            let keys = chords.map(|chord| Key {
                chord,
                remove: None,
            });
            let icon = action.icon.as_deref().map(config::icon);
            let mut row = Row::new(format!("action:{at}"), action.label.clone())
                .icon(icon.or_else(|| sign("\u{f0e7}")))
                .about(told(&action.run, action.open.as_ref(), &action.when))
                .words("action program")
                .control(Control::Keys(keys.collect()))
                .enter(move |page, window, cx| page.edit_action(Some(at), window, cx))
                .remove(move |page, _, cx| page.take_out("actions", at, &what, cx));
            row.shift = Some(self.shift("actions", at));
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
        let config = self.host.config();
        let action = at.and_then(|at| config.actions.get(at));
        let old = entry(action.map(|one| json!(one)));
        self.edit(Edit::Action { at }, action_plans(), old, window, cx);
    }

    pub(super) fn previews(&mut self) -> Vec<Part> {
        self.look_what_plugins_bring();
        let config = self.host.config();
        let mut parts = vec![title("Your previews")];
        for (at, preview) in config.previews.iter().enumerate() {
            let what = preview.title.clone();
            let icon = preview.icon.as_deref().map(config::icon);
            let mut row = Row::new(format!("preview:{at}"), preview.title.clone())
                .icon(icon.or_else(|| sign("\u{f06e}")))
                .about(told(&preview.run, preview.site.as_ref(), &preview.when))
                .words("preview tab website")
                .enter(move |page, window, cx| page.edit_preview(Some(at), window, cx))
                .remove(move |page, _, cx| page.take_out("previews", at, &what, cx));
            row.shift = Some(self.shift("previews", at));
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
        parts.push(Part::Title(
            "Show these".into(),
            "where an item has them".into(),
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
                let mut row = Row::new(format!("tab:{key}"), name.clone())
                    .icon(info.icon.clone().or_else(|| sign("\u{f06e}")))
                    .about(about)
                    .words("preview tab hide show")
                    .control(Control::Switch {
                        on,
                        turn: act(move |page, _, cx| {
                            let mut off = page.host.config().preview.off.clone();
                            if on {
                                off.push(key.clone());
                            } else {
                                off.retain(|have| *have != key);
                            }
                            let word = if on { "off" } else { "on" };
                            page.set(&format!("{what}: {word}"), "preview.off", json!(off), cx);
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
        let old = entry(preview.map(|one| json!(one)));
        self.edit(Edit::Preview { at }, preview_plans(), old, window, cx);
    }

    /// The plugins answer from memory, but there are many questions. Ask them
    /// when the user wants to see it.
    pub(super) fn look_what_plugins_bring(&mut self) {
        if self.brings.is_empty() {
            self.brings = self.host.brings();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::config::Config;

    #[test]
    fn the_forms_know_every_key_of_the_config() {
        let schema = Config::json_schema();
        for (name, plans) in [
            ("UserAction", action_plans()),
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
