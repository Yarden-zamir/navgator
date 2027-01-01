//! The config file. Each part has a default that works without a file.

// spec: docs/specs/settings.md

pub mod change;
pub mod check;

use crate::{
    command::{Bound, Command, Keymap},
    item::{Icon, Item},
    name::ActionName,
    plugin::{Action, Field, Scan},
    problem::Problem,
    product::Product,
    query::{Filter, Query},
    words::slug,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{
    collections::{BTreeMap, HashMap},
    fmt::Display,
};

pub const FILE: &str = "config.toml";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default = "Config::empty", deny_unknown_fields)]
pub struct Config {
    #[serde(rename = "$schema", skip_serializing_if = "Option::is_none")]
    #[schemars(skip)]
    pub schema: Option<String>,
    pub look: Look,
    pub app: App,
    pub list: List,
    /// Where items come from. The first source that brings an item owns it.
    pub sources: Vec<Source>,
    /// What to hide, move up or mark. Later rules win.
    pub rules: Vec<Rule>,
    /// Your own actions, before those of the plugins.
    pub actions: Vec<UserAction>,
    pub preview: PreviewSettings,
    /// Hide or reorder plugin actions, keyed by `plugin:id` or `id`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub action_overrides: BTreeMap<String, ActionOverride>,
    /// Plugins that do nothing: they bring no items, previews and actions, and
    /// nothing of them runs in the background.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    /// Keys that work in every app, such as "ctrl+alt+v" = "in:clipboard".
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub shortcuts: BTreeMap<String, Shortcut>,
    /// Searches with a name, which `view:name` finds.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub views: Vec<View>,
    /// Your own previews.
    pub previews: Vec<UserPreview>,
    /// Your own ways to create something.
    pub create: Vec<Recipe>,
    /// Keys, such as "cmd+j" = "actions". "off" turns a key off.
    pub keys: BTreeMap<String, String>,
    /// Settings of the plugins, by plugin id.
    #[schemars(with = "BTreeMap<String, Map<String, Value>>")]
    pub plugins: BTreeMap<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self::parse("", &Product::BARE).expect("the default config is valid")
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// The name of a theme: quiet, neo-brutalism, console, catppuccin,
    /// tokyo-night, or a file in the themes folder.
    pub theme: String,
    pub mode: Mode,
    pub density: Density,
    /// Text size in points. Everything scales with it.
    #[schemars(range(min = 8, max = 40))]
    pub size: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self { theme: "quiet".to_string(), mode: Mode::Auto, density: Density::Normal, size: 14. }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Follow the system.
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Density {
    Compact,
    #[default]
    Normal,
    Roomy,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct App {
    /// The key that shows and hides the app from everywhere. "off" for none.
    pub hotkey: String,
    /// The keyboard layout while the panel is open, such as
    /// "com.apple.keylayout.ABC". Without one, yours stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    /// Hide when another window takes the keyboard.
    pub hide_on_blur: bool,
    /// The program that opens a terminal. {script} is the script to run.
    pub terminal: Option<Vec<String>>,
}

impl Default for App {
    fn default() -> Self {
        Self { hotkey: "alt+space".to_string(), input: None, hide_on_blur: true, terminal: None }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct List {
    pub sort: Sort,
    /// Show the groups, such as owner folders, as the first level.
    pub group: bool,
    /// Give the pull request, the server and the agent of a worktree lines of
    /// their own.
    pub split: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Sort {
    /// Opened here or changed last.
    #[default]
    Recent,
    Opened,
    Changed,
    Created,
    Name,
}

impl Sort {
    /// The time that the order and the list go by.
    pub fn time(self, item: &Item) -> Option<i64> {
        match self {
            Self::Recent | Self::Name => item.recent(),
            Self::Opened => item.opened,
            Self::Changed => item.changed,
            Self::Created => item.created,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct PreviewSettings {
    /// Previews to leave out, by plugin and id, such as "github/issues".
    pub off: Vec<String>,
    /// These come first in the upper row, in this order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub top: Vec<String>,
    /// These have a row of their own below the others, in this order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bottom: Vec<String>,
    /// How long an item shows the tab that you chose last, such as 1h or 7d, or
    /// off.
    #[serde(skip_serializing_if = "is_an_hour")]
    pub remember: String,
    /// Other rows for some items. The last one that fits counts.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layouts: Vec<Layout>,
}

const HOUR: &str = "1h";

fn is_an_hour(text: &str) -> bool {
    text == HOUR
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            off: Vec::new(),
            top: Vec::new(),
            bottom: Vec::new(),
            remember: HOUR.to_string(),
            layouts: Vec::new(),
        }
    }
}

impl PreviewSettings {
    pub fn rows(&self) -> Arrangement {
        Arrangement { off: self.off.clone(), top: self.top.clone(), bottom: self.bottom.clone() }
    }

    pub fn set(&mut self, rows: Arrangement) {
        (self.off, self.top, self.bottom) = (rows.off, rows.top, rows.bottom);
    }

    /// The one for this item. As with rules, a later one counts more.
    pub fn layout(&self, item: &Item, now: i64) -> Option<&Layout> {
        let mut layouts = self.layouts.iter().rev();
        layouts.find(|layout| layout.when.matches(item, now))
    }

    /// The seconds of `remember`. `None` when it is off.
    pub fn remembers(&self) -> Option<i64> {
        crate::query::seconds(&self.remember)
    }
}

/// The previews of some items, in place of those for all items.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Layout {
    /// A search, such as "is:worktree" or "kind:repo !is:local".
    pub when: Filter,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub top: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bottom: Vec<String>,
}

impl Layout {
    pub fn rows(&self) -> Arrangement {
        Arrangement { off: self.off.clone(), top: self.top.clone(), bottom: self.bottom.clone() }
    }

    pub fn set(&mut self, rows: Arrangement) {
        (self.off, self.top, self.bottom) = (rows.off, rows.top, rows.bottom);
    }
}

/// Which previews show, in two rows and in order. The names are those of
/// [`PreviewSettings::off`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arrangement {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub top: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bottom: Vec<String>,
}

impl Arrangement {
    /// In the lower row.
    pub fn is_below(&self, key: &str) -> bool {
        self.bottom.iter().any(|have| have == key)
    }

    /// Its place among those that the user put in order.
    pub fn place(&self, key: &str) -> Option<usize> {
        let row = match self.is_below(key) {
            true => &self.bottom,
            false => &self.top,
        };
        row.iter().position(|have| have == key)
    }

    /// Put the previews of one item in these rows. Those that only other items
    /// have keep their place. The order of the upper row is written down only
    /// when `order` says that the user chose it.
    pub fn arrange(&mut self, top: &[String], bottom: &[String], order: bool) {
        let mine = |key: &String| top.contains(key) || bottom.contains(key);
        let merge = |old: &[String], new: &[String]| {
            let mut new = new.iter().cloned();
            let mut row = Vec::new();
            for key in old {
                match mine(key) {
                    true => row.extend(new.next()),
                    false => row.push(key.clone()),
                }
            }
            row.extend(new);
            row
        };
        self.bottom = merge(&self.bottom, bottom);
        if order || !self.top.is_empty() {
            self.top = merge(&self.top, top);
        }
    }
}

/// One place to get items from. The other keys belong to the plugin.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Source {
    /// The plugin that knows how to list it, such as folders or github.
    pub plugin: String,
    /// A name for `in:`. The default is the plugin id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(flatten)]
    pub options: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Rule {
    /// A search, such as "in:github is:archived".
    pub when: Filter,
    /// Leave these out, unless the search asks for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide: Option<bool>,
    /// Higher comes first, lower comes last.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub boost: Option<i32>,
    /// Whether they show in the list below what they hang on, or only in a
    /// search, in a preview and inside of it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nest: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// A glyph, an emoji, a file, an address or an app.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Load the website preview without asking.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trust_site: Option<bool>,
}

/// What a key that works in every app does.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Shortcut {
    /// Show the panel with this search, or hide it when it shows that already.
    Search(String),
    Run(Doing),
    Press(Press),
}

/// Another key, in the app that has the keyboard.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Press {
    /// The keys, such as "cmd+[".
    pub press: String,
}

/// An action, without the panel.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Doing {
    /// The plugin and the action, such as "git:fetch".
    pub run: String,
    /// The id of the item that it is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
}

/// Some searches under one name. What one of them finds is in it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct View {
    pub name: String,
    pub show: Vec<Filter>,
}

impl View {
    /// Its name as one word: `needs-me`.
    pub fn word(&self) -> String {
        self.name.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-")
    }
}

/// Hide or raise the rank of a plugin action.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct ActionOverride {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hide: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<i32>,
}

/// Texts may hold {path}, {name}, {url}, {site}, {id} and any fact.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UserAction {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Only for items that this search finds.
    #[serde(skip_serializing_if = "Filter::is_empty")]
    pub when: Filter,
    /// The program and its arguments.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub run: Vec<String>,
    /// Open this address instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open: Option<String>,
    /// Run it in a new terminal window.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub terminal: bool,
    /// Where it runs. The default is {path}.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Ask this first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    /// Higher comes first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct UserPreview {
    pub id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(skip_serializing_if = "Filter::is_empty")]
    pub when: Filter,
    /// Show this website, such as "https://grafana.local/d/{name}".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// Show what this program prints. Markdown works.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub run: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rank: Option<i32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Recipe {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Offer it near items that this search finds.
    #[serde(skip_serializing_if = "Filter::is_empty")]
    pub when: Filter,
    #[schemars(with = "Vec<Map<String, Value>>")]
    pub fields: Vec<Field>,
    /// The program and its arguments. Each {field} is one of the fields.
    pub run: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The path of the new thing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
}

impl Source {
    pub fn name(&self) -> &str {
        self.name.as_deref().unwrap_or(&self.plugin)
    }

    /// A look at all of it.
    pub fn scan(&self) -> Scan {
        let options = Value::Object(self.options.clone());
        Scan { source: self.name().to_string(), options, ..Scan::default() }
    }
}

impl Config {
    /// An id for an own action or preview that nothing else has which a key can
    /// be bound to.
    pub fn free_id(&self, name: &str) -> String {
        let taken = |id: &str| {
            !matches!(Bound::from(id), Bound::Action(_))
                || self.actions.iter().any(|one| one.id == id)
                || self.previews.iter().any(|one| one.id == id)
        };
        let slug = Some(slug(name)).filter(|slug| !slug.is_empty());
        crate::free_name(&slug.unwrap_or("mine".to_string()), taken)
    }

    /// A rule hides or shows with the time alone.
    pub fn asks_time(&self) -> bool {
        self.rules.iter().any(|rule| rule.when.query().asks_time())
    }

    /// The searches behind each `view:`, by its word.
    pub fn searches(&self) -> HashMap<String, Vec<Query>> {
        let read = |view: &View| view.show.iter().map(|one| one.query().clone()).collect();
        self.views.iter().map(|view| (view.word(), read(view))).collect()
    }

    fn empty() -> Self {
        Self {
            schema: None,
            look: Look::default(),
            app: App::default(),
            list: List::default(),
            sources: Vec::new(),
            rules: Vec::new(),
            actions: Vec::new(),
            preview: PreviewSettings::default(),
            action_overrides: BTreeMap::new(),
            previews: Vec::new(),
            create: Vec::new(),
            off: Vec::new(),
            shortcuts: BTreeMap::new(),
            views: Vec::new(),
            keys: BTreeMap::new(),
            plugins: BTreeMap::new(),
        }
    }

    /// Read and check a config file. A part that it leaves out has its
    /// default.
    pub fn parse(text: &str, product: &Product) -> Result<Self, Problem> {
        // From the text, so that a mistake names its line.
        let given = toml::from_str::<toml::Table>(text).map_err(mistake)?;
        if is_old(&given) {
            return Err(Problem::new(format!("This config is from an older {}", product.name))
                .because(format!("Its format is new. Start with a new one (in a terminal: {} config fresh). The old file stays beside it.", product.id))
                .fix(Action::command(Command::FreshConfig)));
        }
        let mut config = toml::from_str::<Self>(text).map_err(mistake)?;
        let default =
            toml::from_str::<Self>(product.defaults).expect("the default config is valid");
        if !given.contains_key("sources") {
            config.sources = default.sources;
        }
        if !given.contains_key("rules") {
            config.rules = default.rules;
        }
        // As with a theme that is not there, the rest still works.
        let size = &mut config.look.size;
        *size = match size.is_nan() {
            true => Look::default().size,
            false => size.clamp(8., 40.),
        };
        let remember = &config.preview.remember;
        if remember != "off" && config.preview.remembers().is_none() {
            return Err(mistake(format!(
                "preview.remember is {remember:?}, but it needs a time such as 30m, 1h or 7d, or off"
            )));
        }
        config.keymap().map_err(mistake)?;
        Ok(config)
    }

    pub fn keymap(&self) -> Result<Keymap, String> {
        Keymap::with(&self.keys)
    }

    /// Look up an override for a plugin action by `plugin:id`, then by `id`.
    pub fn action_override(&self, plugin: &str, id: &str) -> Option<&ActionOverride> {
        self.action_overrides
            .get(ActionName::whole(plugin, id).as_str())
            .or_else(|| self.action_overrides.get(id))
    }

    pub fn json_schema() -> Value {
        serde_json::to_value(schemars::schema_for!(Config)).expect("the schema is JSON")
    }
}

fn mistake(cause: impl Display) -> Problem {
    Problem::new("The config has a mistake").because(cause)
}

/// Up to version 0.13: folders were in `[paths]`, and actions in a table.
fn is_old(given: &toml::Table) -> bool {
    ["paths", "ui", "web"].iter().any(|key| given.contains_key(*key))
        || given.get("actions").is_some_and(toml::Value::is_table)
}

/// The icon that a text in the config means.
pub fn icon(text: &str) -> Icon {
    if text.starts_with("http://") || text.starts_with("https://") {
        Icon::Url(text.to_string())
    } else if text.ends_with(".app") || text.starts_with("app:") {
        Icon::App(text.trim_start_matches("app:").to_string())
    } else if text.starts_with(['/', '~']) {
        Icon::File(text.to_string())
    } else {
        Icon::Glyph(text.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REEF: Product = Product {
        defaults:
            "[[sources]]\nplugin = \"reef\"\n[[rules]]\nwhen = \"is:archived\"\nhide = true\n",
        ..Product::BARE
    };

    // spec: docs/specs/previews.md#4
    #[test]
    fn previews_have_two_rows_and_an_order() {
        let list = |text: &str| text.split_whitespace().map(str::to_string).collect::<Vec<_>>();
        let mut rows = Arrangement::default();
        for (top, bottom, order, then) in [
            ("readme files", "git", false, ("", "git")),
            ("files readme", "git", true, ("files readme", "git")),
            // An item without files changes nothing for those that have some.
            ("cargo readme", "hub git", true, ("files cargo readme", "hub git")),
            ("readme git", "hub", true, ("files cargo readme git", "hub")),
        ] {
            rows.arrange(&list(top), &list(bottom), order);
            assert_eq!((rows.top.join(" ").as_str(), rows.bottom.join(" ").as_str()), then);
        }
        assert!(rows.is_below("hub") && !rows.is_below("readme"));
        assert_eq!(["hub", "readme", "new"].map(|key| rows.place(key)), [Some(0), Some(2), None]);
    }

    // spec: docs/specs/search.md#2
    #[test]
    fn a_time_in_a_layout_counts_from_now() {
        let text = "[[preview.layouts]]\nwhen = \"changed:<7d\"\ntop = [\"git\"]\n";
        let preview = Config::parse(text, &REEF).expect("valid").preview;
        let now = 100 * 86_400;
        let mut item = Item { changed: Some(now - 86_400), ..Item::default() };
        assert!(preview.layout(&item, now).is_some());
        item.changed = Some(now - 30 * 86_400);
        assert!(preview.layout(&item, now).is_none());
    }

    // spec: docs/specs/settings.md#1
    #[test]
    fn a_part_that_is_not_there_has_its_default() {
        let config = Config::parse("", &REEF).expect("valid");
        assert!(!config.sources.is_empty() && !config.rules.is_empty());
        for rule in &config.rules {
            assert_eq!(rule.when.query().to_string(), rule.when.to_string(), "no lost term");
        }
        let text = "[[sources]]\nplugin = \"folders\"\npath = \"~/tide\"\n";
        let own = Config::parse(text, &REEF).expect("valid");
        assert_eq!((own.sources.len(), own.sources[0].name()), (1, "folders"));
        assert_eq!(own.sources[0].options["path"], "~/tide", "the keys of its plugin stay");
        assert_eq!(own.rules, config.rules);
    }

    // spec: docs/specs/settings.md#2
    #[test]
    fn mistakes_say_where_they_are() {
        for (text, part) in [
            ("[look]\nthem = \"x\"\n", "them"),
            ("[keys]\n\"cmd+\" = \"open\"\n", "cmd+"),
            ("[[rules]]\nwen = \"x\"\n", "wen"),
            ("[preview]\nremember = \"long\"\n", "long"),
        ] {
            let problem = Config::parse(text, &REEF).expect_err(text);
            assert!(problem.to_string().contains(part), "{problem}");
        }
    }

    // spec: docs/specs/settings.md#2
    #[test]
    fn a_text_size_that_nobody_can_read_keeps_the_rest() {
        for (size, used) in
            [("0", 8.), ("-10", 8.), ("900", 40.), ("inf", 40.), ("nan", 14.), ("17.5", 17.5)]
        {
            let text = format!("[look]\nsize = {size}\ntheme = \"console\"\n");
            let look = Config::parse(&text, &REEF).expect("the rest works").look;
            assert_eq!((look.size, look.theme.as_str()), (used, "console"));
        }
    }
}
