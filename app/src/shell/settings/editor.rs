//! The form that opens below a row, and what its values become.

use super::{
    fields::{Fields, Plan, Shape},
    trial::Trial,
    words::slug,
    Page,
};
use gpui::{Context, Entity, SharedString, Window};
use gpui_component::input::InputState;
use navgator_core::{
    item::ItemId,
    list::{self, HiddenReason, Matches},
    plugin::{Cancel, Event, Suggestion},
    problem::Problem,
    starter,
};
use serde_json::{json, Map, Value};
use std::rc::Rc;

/// Rows in the list below a field.
const SHOWN: usize = 7;

/// What the form is for. `at` is the place of the entry in its list, `None` for
/// a new one.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Source {
        plugin: String,
        at: Option<usize>,
    },
    Rule {
        at: Option<usize>,
    },
    Action {
        at: Option<usize>,
    },
    Preview {
        at: Option<usize>,
    },
    /// `[plugins.<id>]`
    Plugin(String),
    NewPlugin,
    /// Find an item that does not show.
    Lookup,
    Terminal,
}

pub struct Editor {
    /// The row that it hangs below.
    pub key: SharedString,
    pub edit: Edit,
    pub fields: Fields,
    /// The entry as it was.
    pub old: Map<String, Value>,
    pub problem: Option<Problem>,
    pub trial: Option<Trial>,
    /// What the search in the form finds.
    pub matches: Option<Matches>,
    turn: u64,
    suggesting: Cancel,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.suggesting.cancel();
    }
}

impl Edit {
    /// The list in the config and the place in it.
    pub fn entry(&self) -> Option<(&'static str, Option<usize>)> {
        match self {
            Self::Source { at, .. } => Some(("sources", *at)),
            Self::Rule { at } => Some(("rules", *at)),
            Self::Action { at } => Some(("actions", *at)),
            Self::Preview { at } => Some(("previews", *at)),
            _ => None,
        }
    }

    pub fn is_new(&self) -> bool {
        matches!(self.entry(), Some((_, None))) || *self == Self::NewPlugin
    }

    /// The start of the keys of its rows.
    fn row(&self) -> &'static str {
        match self {
            Self::Source { .. } => "source",
            Self::Rule { .. } => "rule",
            Self::Action { .. } => "action",
            Self::Preview { .. } => "preview",
            _ => "",
        }
    }
}

impl Page {
    /// Open a form below the selected row.
    pub(super) fn edit(
        &mut self,
        edit: Edit,
        plans: Vec<Plan>,
        old: Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = self.row().map(|row| row.key.clone()).unwrap_or_default();
        self.stop_recording();
        self.problem = None;
        self.sure = None;
        self.editor = Some(Editor {
            key,
            edit,
            fields: Fields::new(plans, &old, window, cx),
            old,
            problem: None,
            trial: None,
            matches: None,
            turn: 0,
            suggesting: Cancel::default(),
        });
        self.scroll.scroll_to_item(self.at);
        self.field_changed(window, cx);
        self.focus(window, cx);
    }

    pub(super) fn leave_editor(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        self._wait = None;
        cx.notify();
    }

    /// The text field that needs the keyboard.
    pub fn input(&self) -> Option<Entity<InputState>> {
        if self.recording.is_some() {
            return None;
        }
        match &self.editor {
            Some(editor) => editor.fields.input(),
            None => Some(self.search.clone()),
        }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match self.input() {
            Some(input) => input.update(cx, |input, cx| input.focus(window, cx)),
            None => window.focus(&self.root, cx),
        }
    }

    /// The user clicked into a field.
    pub(super) fn field_focus(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let fields = editor.fields.all.iter();
        let at = fields
            .enumerate()
            .find(|(_, field)| field.input.as_ref() == Some(input))
            .map(|(at, _)| at);
        if let Some(at) = at.filter(|at| *at != editor.fields.active) {
            editor.fields.active = at;
            self.suggest(window, cx);
        }
    }

    /// Another value: what does it lead to, and what can follow?
    pub(super) fn field_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = self.host.catalog();
        let now = self.host.world().now();
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.problem = None;
        let mut fields = editor.fields.all.iter();
        let when = fields.find(|field| field.plan.shape == Shape::Query);
        editor.matches = when.map(|field| {
            let text = field.text(cx);
            list::rule_matches(&catalog, &text, now, 4)
        });
        self.try_soon(window, cx);
        self.suggest(window, cx);
    }

    fn suggest(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let turn = self.next_turn();
        let (host, send) = (self.host.clone(), self.news.clone());
        let hidden = self.editor.as_ref().filter(|one| one.edit == Edit::Lookup);
        let hidden = hidden.and_then(|editor| editor.fields.field());
        let hidden = hidden.map(|field| self.hidden(&field.text(cx)));
        let Some(editor) = &mut self.editor else {
            return;
        };
        editor.suggesting.cancel();
        editor.turn = turn;
        editor.fields.picked = None;
        let values = editor.fields.all.iter();
        let values = values.map(|one| (one.plan.key.clone(), one.text(cx)));
        let values = values.collect();
        let found = match (editor.fields.field(), &editor.edit) {
            (_, Edit::Lookup) => hidden.unwrap_or_default(),
            (Some(field), _) if field.plan.shape == Shape::Query => {
                let input = field.input.as_ref().map(|input| input.read(cx));
                let (text, cursor) = input
                    .map(|input| (input.value().to_string(), input.cursor()))
                    .unwrap_or_default();
                complete(&host, &text, cursor)
            }
            (Some(field), Edit::Source { plugin, .. }) if field.plan.suggests => {
                editor.suggesting =
                    host.suggest_source(plugin, &field.plan.key, &values, move |event| {
                        if let Event::Item(all) = event {
                            // The page may be closed by now.
                            let _ = send.send(super::News::Suggested(turn, all));
                        }
                    });
                // The old ones stay until the new ones are here.
                return cx.notify();
            }
            _ => Vec::new(),
        };
        editor.fields.suggestions = found;
        cx.notify();
    }

    pub(super) fn suggested(&mut self, turn: u64, mut all: Vec<Suggestion>) {
        if let Some(editor) = self.editor.as_mut().filter(|one| one.turn == turn) {
            let now = editor.fields.field().map(|field| field.plan.key.clone());
            let have = self.host.config();
            // What is typed already is no suggestion, and neither is a source
            // that is there.
            if let (Edit::Source { plugin, .. }, Some(key)) = (&editor.edit, now) {
                all.retain(|one| {
                    !have.sources.iter().any(|source| {
                        source.plugin == *plugin
                            && source.options.get(&key) == Some(&json!(one.value))
                    })
                });
            }
            all.truncate(SHOWN);
            editor.fields.suggestions = all;
            editor.fields.picked = None;
        }
    }

    /// Take a suggestion into the field, or act on what the lookup found.
    pub(super) fn accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        let Some(one) = editor.fields.suggestions.get(at).cloned() else {
            return;
        };
        if editor.edit == Edit::Lookup {
            self.show_always(&ItemId::new(&one.value), &one.label, cx);
            return self.field_changed(window, cx);
        }
        let query = editor.fields.field().map(|field| field.plan.shape.clone());
        let mut value = one.value;
        if query == Some(Shape::Query) && !value.ends_with(':') {
            value.push(' ');
        }
        if let Some(input) = editor.fields.input() {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.field_changed(window, cx);
        // A finished word needs no more words, but a folder has more inside.
        if query != Some(Shape::Query) {
            if let Some(editor) = &mut self.editor {
                editor.suggesting.cancel();
                editor.fields.suggestions.clear();
            }
        }
        self.focus(window, cx);
    }

    // ---------------------------------------------------------------- save

    pub(super) fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        if !editor.fields.check(cx) {
            self.focus(window, cx);
            return cx.notify();
        }
        let edit = editor.edit.clone();
        let values = editor.fields.values(&editor.old, cx);
        let result = match &edit {
            Edit::Lookup => return,
            Edit::NewPlugin => return self.make_plugin(&values, window, cx),
            Edit::Terminal => {
                let program = values.get("terminal").cloned().unwrap_or(Value::Null);
                self.edits.set("Terminal", "app.terminal", &program)
            }
            Edit::Plugin(id) => self.save_plugin(id, values),
            _ => self.save_entry(&edit, values),
        };
        match result {
            Ok(()) => {
                self.leave_editor(cx);
                self.finish(Ok(()));
                self.refresh(cx);
                if let Some((list, None)) = edit.entry() {
                    let count = self.count(list);
                    let key = format!("{}:{}", edit.row(), count.saturating_sub(1));
                    self.select(&key, cx);
                }
            }
            Err(problem) => {
                if let Some(editor) = &mut self.editor {
                    editor.problem = Some(problem);
                }
                cx.notify();
            }
        }
        self.focus(window, cx);
    }

    fn count(&self, list: &str) -> usize {
        let config = self.host.config();
        match list {
            "sources" => config.sources.len(),
            "rules" => config.rules.len(),
            "actions" => config.actions.len(),
            _ => config.previews.len(),
        }
    }

    fn save_entry(&self, edit: &Edit, mut values: Map<String, Value>) -> Result<(), Problem> {
        let Some((list, at)) = edit.entry() else {
            return Ok(());
        };
        let text = |key: &str| values.get(key).and_then(Value::as_str).unwrap_or_default();
        let name = match edit {
            Edit::Source { plugin, .. } => match text("name") {
                "" => plugin.clone(),
                name => name.to_string(),
            },
            Edit::Rule { .. } => text("when").to_string(),
            Edit::Action { .. } => text("label").to_string(),
            _ => text("title").to_string(),
        };
        match edit {
            Edit::Rule { .. } if values.keys().all(|key| key == "when") => {
                return Err(Problem::new("This rule changes nothing")
                    .because("Say what happens to the items that it finds."));
            }
            Edit::Action { .. } => one_of(&values, "run", "open", "an address")?,
            Edit::Preview { .. } => one_of(&values, "run", "site", "a website")?,
            _ => {}
        }
        if matches!(edit, Edit::Action { .. } | Edit::Preview { .. }) && text("id").is_empty() {
            let id = self.free_id(&name);
            values.insert("id".to_string(), json!(id));
        }
        let word = if at.is_some() { "Change" } else { "Add" };
        let entry = Value::Object(values);
        self.edits
            .list(&format!("{word} {name}"), list, |all| match at {
                Some(at) if at < all.len() => all[at] = entry,
                _ => all.push(entry),
            })
    }

    /// An id that no action and no preview of the user has.
    fn free_id(&self, name: &str) -> String {
        let config = self.host.config();
        let actions = config.actions.iter().map(|one| &one.id);
        let taken = actions
            .chain(config.previews.iter().map(|one| &one.id))
            .collect::<Vec<_>>();
        let slug = match slug(name) {
            slug if slug.is_empty() => "mine".to_string(),
            slug => slug,
        };
        let more = (2..).map(|number| format!("{slug}-{number}"));
        std::iter::once(slug.clone())
            .chain(more)
            .find(|id| !taken.contains(&id))
            .expect("there is always another number")
    }

    /// Take an entry out of its list.
    pub(super) fn take_out(
        &mut self,
        list: &'static str,
        at: usize,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        self.leave_editor(cx);
        let remove = |all: &mut Vec<Value>| {
            if at < all.len() {
                all.remove(at);
            }
        };
        self.edit_list(&format!("Remove {name}"), list, remove, cx);
    }

    /// Moves an entry up or down in its list.
    #[allow(clippy::type_complexity)] // The type of `Row::shift`.
    pub(super) fn shift(
        &self,
        list: &'static str,
        at: usize,
    ) -> Rc<dyn Fn(&mut Page, isize, &mut Window, &mut Context<Page>)> {
        Rc::new(move |page, by, _, cx| {
            let Some(to) = at
                .checked_add_signed(by)
                .filter(|to| *to < page.count(list))
            else {
                return;
            };
            let key = page.row().map(|row| row.key.clone()).unwrap_or_default();
            page.leave_editor(cx);
            let what = if by < 0 { "Move up" } else { "Move down" };
            if page.edit_list(what, list, |all| all.swap(at, to), cx) {
                // The selection goes along.
                if let Some((start, _)) = key.rsplit_once(':') {
                    page.select(&format!("{start}:{to}"), cx);
                }
            }
        })
    }

    // -------------------------------------------------------------- lookup

    /// Items that do not show and have these words, with the reason.
    fn hidden(&self, text: &str) -> Vec<Suggestion> {
        let catalog = self.host.catalog();
        let text = text.to_lowercase();
        let words = text.split_whitespace().collect::<Vec<_>>();
        let hidden = catalog.entries.iter().filter(|entry| entry.hidden);
        hidden
            .map(|entry| {
                let prefix = entry.item.prefix.as_deref().unwrap_or_default();
                (entry, format!("{prefix}{}", entry.item.name))
            })
            .filter(|(_, name)| {
                let name = name.to_lowercase();
                words.iter().all(|word| name.contains(word))
            })
            .take(SHOWN)
            .map(|(entry, name)| Suggestion {
                value: entry.item.id.to_string(),
                label: name,
                about: match self.host.why_hidden(&entry.item.id) {
                    Some(HiddenReason::Rule { when, .. }) => format!("the rule {when}"),
                    Some(HiddenReason::UserMark) => "you hid it".to_string(),
                    None => String::new(),
                },
                icon: entry.item.icon.clone(),
            })
            .collect()
    }

    /// The word of the user is stronger than every rule.
    fn show_always(&mut self, id: &ItemId, name: &str, cx: &mut Context<Self>) {
        let result = self
            .edits
            .hide(&format!("Always show {name}"), id, Some(false));
        self.finish(result);
        self.refresh(cx);
    }
}

fn one_of(values: &Map<String, Value>, run: &str, open: &str, what: &str) -> Result<(), Problem> {
    match (values.contains_key(run), values.contains_key(open)) {
        (false, false) => Err(Problem::new(format!("It needs a program or {what}"))
            .because("Fill in one of the two.")),
        (true, true) => Err(Problem::new(format!("It has a program and {what}"))
            .because("Only one of them can run. Leave the other one empty.")),
        _ => Ok(()),
    }
}

/// Ways to go on with a search. The value is the whole new text.
fn complete(host: &navgator_core::host::Host, text: &str, cursor: usize) -> Vec<Suggestion> {
    let options = list::complete(&host.catalog(), text, cursor.min(text.len()));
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
            Suggestion {
                value,
                label: one.text,
                about: one.about,
                icon: None,
            }
        })
        .collect()
}

/// A name for a plugin becomes its id.
pub(super) fn plugin_id(values: &Map<String, Value>) -> String {
    let name = values.get("id").and_then(Value::as_str).unwrap_or_default();
    if starter::valid_id(name) {
        name.to_string()
    } else {
        slug(name)
    }
}
