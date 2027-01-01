//! What each form asks, and the values that it starts with.

use super::{address, Edit};
use crate::shell::form::{
    plan::{on_off, Pair, Plan, Shape},
    schema::plans,
};
use navgator_core::{host::Host, user};
use serde_json::{json, Map, Value};

/// How far "earlier" moves an item. Opened today counts about as much.
const FAR: i32 = 5;
const RANK: Shape = Shape::Step { least: -1000, most: 1000, by: 10 };
const WHEN: &str =
    "Pick what they are. Empty means all. The text is as in the search box, such as lang:rust or has:package.json";
/// The keys of an action are in another part of the config.
const KEYS: &str = "#keys";
/// Runs an action as it is in the form.
pub(super) const TRY: &str = "#try";
/// Which of two things an entry does. The form asks; the config shows it by the
/// key that is there.
const DOES: &str = "#does";

fn pair(value: Value, label: impl Into<gpui::SharedString>) -> Pair {
    (value, label.into())
}

/// Yes, no, or no word about it.
fn yes_or_no(yes: &'static str, no: &'static str) -> Shape {
    let all = [(json!(true), yes), (Value::Null, "As it is"), (json!(false), no)];
    Shape::One(all.map(|(value, label)| pair(value, label)).to_vec())
}

fn does(run: &'static str, other: &'static str, name: &'static str) -> Plan {
    let all = vec![pair(json!("run"), run), pair(json!(other), name)];
    Plan::new(DOES, "What it does", Shape::One(all))
}

fn icon(app: &str) -> Plan {
    let hint = format!("A sign, an emoji, an address of a picture, or an app such as {app}");
    Plan::new("icon", "Icon", Shape::Icon).hint(hint)
}

fn when() -> Plan {
    Plan::new("when", "Only for these items", Shape::Query).hint(WHEN)
}

fn program() -> Plan {
    Plan::new("run", "Program and its arguments", Shape::Words).only(DOES, "run").inserts()
}

/// `tries` when there is an item to try it on.
fn action_plans(tries: bool) -> Vec<Plan> {
    let mut plans = vec![
        Plan::new("label", "Name", Shape::Text).required(),
        does("Runs a program", "open", "Opens an address"),
        program().hint("Such as open -a Zed {path}. A { offers the values of the item."),
        Plan::new("open", "Address", Shape::Text)
            .only(DOES, "open")
            .inserts()
            .hint("Such as {url}/issues. A { offers the values of the item."),
        Plan::new("terminal", "In a new terminal window", on_off())
            .only(DOES, "run")
            .hint("With the program of app.terminal"),
        when(),
        Plan::new(KEYS, "Keys", Shape::Keys),
        icon("Zed.app"),
        Plan::new("confirm", "Ask this first", Shape::Text)
            .hint("For something that cannot be undone"),
        Plan::new("folder", "Folder to run in", Shape::Text)
            .only(DOES, "run")
            .hint("Empty means {path}"),
        Plan::new("rank", "Rank", RANK)
            .hint("Higher comes first. Without it, yours come first in the order of this list."),
    ];
    if tries {
        plans.push(Plan::new(TRY, "Try it", Shape::Press).hint("On the selected item, unsaved"));
    }
    plans
}

fn preview_plans() -> Vec<Plan> {
    vec![
        Plan::new("title", "Name", Shape::Text).required(),
        does("Shows what a program prints", "site", "Shows a website"),
        program().hint("Such as tail -20 {path}/notes.txt. Colors and Markdown work."),
        Plan::new("site", "Website", Shape::Text)
            .only(DOES, "site")
            .inserts()
            .hint("Such as https://grafana.local/d/{name}. A { offers the values of the item."),
        when(),
        icon("Zed.app"),
        Plan::new("rank", "Rank", RANK).hint("Higher comes first. The README has 50."),
    ]
}

fn rule_plans(boost: &Value) -> Vec<Plan> {
    let mut places = vec![
        pair(json!(FAR), "Earlier"),
        pair(Value::Null, "As it is"),
        pair(json!(-FAR), "Later"),
    ];
    if !places.iter().any(|(value, _)| value == boost) {
        // A number from the file stays what it is.
        places.insert(0, pair(boost.clone(), format!("By {boost}")));
    }
    vec![
        Plan::new("when", "These items", Shape::Query)
            .hint("Pick what they are. The text is as in the search box: is:archived, @acorn, #work, lang:rust, changed:>90d, !is:mine")
            .required(),
        Plan::new("hide", "In the list", yes_or_no("Hide", "Show"))
            .hint("A search for the name still finds what is hidden"),
        Plan::new("boost", "Place", Shape::One(places))
            .hint(format!("Earlier adds {FAR} to the rank, Later takes {FAR} away (boost)")),
        Plan::new("nest", "Below what they belong to", yes_or_no("In the list", "Only inside of it"))
            .hint("What belongs to something shows on its line. A search always finds it"),
        Plan::new("tags", "Add tags", Shape::List),
        icon("Xcode.app"),
        Plan::new("trust_site", "Website in the preview", yes_or_no("Load at once", "Ask first"))
            .hint("Loading runs its JavaScript and tells its server your address (WKWebView)"),
    ]
}

fn source_plans(host: &Host, plugin: &str) -> Vec<Plan> {
    let schema = host.plugins().find(|info| info.id == plugin).and_then(|info| info.source);
    let mut all = plans(&schema.unwrap_or_default());
    let name =
        Plan::new("name", "Name", Shape::Text).hint("For the list and for searches, as in in:name");
    all.push(Plan { default: json!(plugin), ..name });
    all
}

impl Edit {
    /// `tries` when there is an item that an action can be tried on.
    pub(super) fn form(&self, host: &Host, tries: bool) -> (Vec<Plan>, Map<String, Value>) {
        let config = host.config();
        let mut old = self.entry();
        let plans = match self {
            _ if self.plugin().is_some() => source_plans(host, self.plugin().unwrap_or_default()),
            Self::New("rules", was) | Self::Entry("rules", was) => rule_plans(&was["boost"]),
            Self::New(list, was) | Self::Entry(list, was) => {
                let is_action = *list == "actions";
                let address = address(list).unwrap_or_default();
                if was.get("id").is_some() {
                    // An address wins, as when it runs.
                    let does = if was.get(address).is_some() { address } else { "run" };
                    old.insert(DOES.to_string(), json!(does));
                }
                if let (true, Some(id)) = (is_action, was["id"].as_str()) {
                    let keymap = config.keymap().unwrap_or_default();
                    let chords = keymap.chords_that(|bound| bound.fits(user::ID, id));
                    let keys = chords.into_iter().map(|chord| json!(chord.to_string()));
                    old.insert(KEYS.to_string(), keys.collect());
                }
                if is_action {
                    action_plans(tries)
                } else {
                    preview_plans()
                }
            }
            Self::Plugin(id) => {
                let info = host.plugins().find(|info| info.id == *id).unwrap_or_default();
                let set = config.plugins.get(id).and_then(Value::as_object);
                old = set.cloned().unwrap_or_default();
                plans(&info.settings.unwrap_or_default())
            }
            Self::NewPlugin => {
                let plan = Plan::new("id", "Name", Shape::Text).required();
                vec![plan.hint("Letters, digits, - and _, such as ssh-fleet")]
            }
            Self::Lookup => vec![Plan::new("name", "Name of the item", Shape::Text)],
            Self::Terminal => {
                old.insert("terminal".to_string(), json!(config.app.terminal));
                vec![Plan::new("terminal", "Program and its arguments", Shape::Words)
                    .hint("{script} is the script to run, such as: open -na Ghostty --args -e {script}. Leave it empty for Ghostty or Terminal.")]
            }
        };
        (plans, old)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::config::Config;

    // spec: docs/specs/settings.md#8
    #[test]
    fn the_forms_know_every_key_of_the_config() {
        let schema = Config::json_schema();
        for (name, plans) in [
            ("UserAction", action_plans(true)),
            ("UserPreview", preview_plans()),
            ("Rule", rule_plans(&Value::Null)),
        ] {
            let all = schema["definitions"][name]["properties"].as_object().expect(name);
            // The app makes the id from the name.
            let mut keys = all.keys().filter(|key| *key != "id");
            let missing = keys.find(|key| !plans.iter().any(|plan| plan.key == **key));
            assert_eq!(missing, None, "{name}");
        }
    }
}
