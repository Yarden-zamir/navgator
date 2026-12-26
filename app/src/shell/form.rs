//! A form: what an action needs to know, tags, a note, a name or a source.

use super::{News, Overlay, Shell};
use crate::components::input;
use gpui::{prelude::*, Context, Entity, SharedString, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use navgator_core::{
    command::{Chord, Command},
    item::{Item, ItemId},
    plugin::{Action, Cancel, Event, Field, FieldKind, Outlook, Suggestion, Values},
    problem::Problem,
};
use serde_json::Value;
use std::sync::Arc;

/// What the form is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Action(Action),
    Tags(ItemId),
    Note(ItemId),
    Name(ItemId),
    /// A new source with this plugin.
    Source(String),
}

pub struct FormField {
    pub field: Field,
    /// `None` for a choice or a switch, which `value` holds.
    pub input: Option<Entity<InputState>>,
    value: String,
}

pub struct Form {
    pub title: SharedString,
    pub note: SharedString,
    /// What the button says.
    pub verb: SharedString,
    pub done: Done,
    pub item: Option<Arc<Item>>,
    pub fields: Vec<FormField>,
    pub active: usize,
    pub outlook: Outlook,
    /// The user tried to send it, so say what is missing.
    pub tried: bool,
    pub problem: Option<Problem>,
    pub suggestions: Vec<Suggestion>,
    pub picked: Option<usize>,
    pub running: Option<u64>,
    suggesting: Cancel,
    turn: u64,
    _changes: Vec<Subscription>,
}

impl Form {
    pub fn input(&self) -> Option<Entity<InputState>> {
        self.fields.get(self.active)?.input.clone()
    }

    pub fn values(&self, cx: &gpui::App) -> Values {
        self.fields
            .iter()
            .map(|field| (field.field.id.clone(), field.text(cx)))
            .collect()
    }

    /// The field counts only while another one has a certain value.
    pub fn shows(&self, at: usize, cx: &gpui::App) -> bool {
        let Some((other, wanted)) = &self.fields[at].field.only else {
            return true;
        };
        self.fields
            .iter()
            .find(|field| field.field.id == *other)
            .is_some_and(|field| field.text(cx) == *wanted)
    }

    pub fn wrong(&self, at: usize, cx: &gpui::App) -> Option<SharedString> {
        let field = &self.fields[at];
        let wrong = self
            .outlook
            .wrong
            .iter()
            .find(|(id, _)| *id == field.field.id);
        if let Some((_, text)) = wrong {
            return Some(text.clone().into());
        }
        let missing = self.tried && field.field.required && field.text(cx).trim().is_empty();
        missing.then(|| format!("{} is missing", field.field.label).into())
    }

    /// Everything that it needs is there. Else it goes to the first gap.
    pub(super) fn check(&mut self, cx: &gpui::App) -> bool {
        self.tried = true;
        let gap =
            (0..self.fields.len()).find(|&at| self.shows(at, cx) && self.wrong(at, cx).is_some());
        if let Some(gap) = gap {
            self.active = gap;
        }
        gap.is_none()
    }

    pub(super) fn fill(&mut self, values: &Values, window: &mut Window, cx: &mut gpui::App) {
        for field in &mut self.fields {
            if let Some(value) = values.get(&field.field.id) {
                field.set(value, window, cx);
            }
        }
    }

    pub(super) fn suggested(&mut self, turn: u64, suggestions: Vec<Suggestion>) {
        if turn == self.turn {
            self.suggestions = suggestions;
            self.suggestions.truncate(50);
            self.picked = None;
        }
    }

    fn walk(&mut self, by: isize, cx: &gpui::App) {
        let count = self.fields.len() as isize;
        let mut at = self.active as isize;
        for _ in 0..count {
            at = (at + by).rem_euclid(count);
            if self.shows(at as usize, cx) {
                break;
            }
        }
        self.active = at as usize;
        self.suggestions.clear();
        self.picked = None;
    }
}

impl FormField {
    pub fn text(&self, cx: &gpui::App) -> String {
        match &self.input {
            Some(input) => input.read(cx).value().to_string(),
            None => self.value.clone(),
        }
    }

    fn set(&mut self, value: &str, window: &mut Window, cx: &mut gpui::App) {
        match &self.input {
            Some(input) => {
                let value = value.to_string();
                input.update(cx, |input, cx| input.set_value(value, window, cx));
            }
            None => self.value = value.to_string(),
        }
    }

    /// The next value of a choice or a switch.
    fn turn(&mut self, by: isize) {
        match &self.field.kind {
            FieldKind::Switch => {
                self.value = (self.value != "true").to_string();
            }
            FieldKind::Choice(all) if !all.is_empty() => {
                let at = all.iter().position(|one| one.value == self.value);
                let next = (at.unwrap_or(0) as isize + by).rem_euclid(all.len() as isize);
                self.value.clone_from(&all[next as usize].value);
            }
            _ => {}
        }
    }

    /// The text field of this field, to draw.
    pub fn control(&self) -> Option<gpui_component::input::Input> {
        self.input.as_ref().map(input)
    }
}

impl Shell {
    #[allow(clippy::too_many_arguments)] // They are the parts of a form.
    fn show_form(
        &mut self,
        title: impl Into<SharedString>,
        verb: &'static str,
        done: Done,
        item: Option<Arc<Item>>,
        fields: Vec<Field>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut changes = Vec::new();
        let fields = fields
            .into_iter()
            .map(|field| {
                let typed = !matches!(field.kind, FieldKind::Choice(_) | FieldKind::Switch);
                let input = typed.then(|| {
                    let input = cx.new(|cx| {
                        let mut input = InputState::new(window, cx).placeholder(field.hint.clone());
                        // Unlike a default value, this puts the cursor behind it.
                        input.set_value(field.value.clone(), window, cx);
                        input
                    });
                    changes.push(cx.subscribe_in(
                        &input,
                        window,
                        |this, input, event, window, cx| match event {
                            InputEvent::Change => this.form_changed(window, cx),
                            InputEvent::Focus => this.form_focus(input, cx),
                            _ => {}
                        },
                    ));
                    input
                });
                // A choice without a value is its first one.
                let value = match &field.kind {
                    FieldKind::Choice(all) if field.value.is_empty() => {
                        all.first().map(|one| one.value.clone()).unwrap_or_default()
                    }
                    FieldKind::Switch if field.value.is_empty() => "false".to_string(),
                    _ => field.value.clone(),
                };
                FormField {
                    field,
                    input,
                    value,
                }
            })
            .collect();
        let note = item
            .as_ref()
            .map(|item| item.name.clone())
            .unwrap_or_default();
        let form = Form {
            title: title.into(),
            note: note.into(),
            verb: verb.into(),
            done,
            item,
            fields,
            active: 0,
            outlook: Outlook::default(),
            tried: false,
            problem: None,
            suggestions: Vec::new(),
            picked: None,
            running: None,
            suggesting: Cancel::default(),
            turn: 0,
            _changes: changes,
        };
        self.show_overlay(Overlay::Form(Box::new(form)), window, cx);
        self.form_changed(window, cx);
    }

    pub(super) fn show_action_form(
        &mut self,
        action: Action,
        item: Option<Arc<Item>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let fields = action.fields.clone();
        let title = action.label.clone();
        self.show_form(
            title,
            "Do it",
            Done::Action(action),
            item,
            fields,
            window,
            cx,
        );
    }

    pub(super) fn edit_tags(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let field = Field {
            id: "tags".to_string(),
            label: "Tags".to_string(),
            kind: FieldKind::Pick,
            value: item.tags.join(" "),
            hint: "Words with a space between them, such as work lang/rust".to_string(),
            ..Field::default()
        };
        self.edit_mark("Tags", Done::Tags(item.id.clone()), item, field, window, cx);
    }

    pub(super) fn edit_note(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let field = Field {
            id: "note".to_string(),
            label: "Note".to_string(),
            value: self.host.marked(&item.id).note.unwrap_or_default(),
            hint: "Only for you. The search finds it.".to_string(),
            ..Field::default()
        };
        self.edit_mark("Note", Done::Note(item.id.clone()), item, field, window, cx);
    }

    pub(super) fn edit_name(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let field = Field {
            id: "name".to_string(),
            label: "Name in the list".to_string(),
            value: self.host.marked(&item.id).name.unwrap_or_default(),
            hint: "Empty shows its own name. The folder keeps its name.".to_string(),
            ..Field::default()
        };
        self.edit_mark("Name", Done::Name(item.id.clone()), item, field, window, cx);
    }

    fn edit_mark(
        &mut self,
        title: &'static str,
        done: Done,
        item: &Item,
        field: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = Some(Arc::new(item.clone()));
        self.show_form(title, "Save", done, item, vec![field], window, cx);
    }

    /// A form from the schema that the plugin gives for its sources.
    pub(super) fn add_source(&mut self, plugin: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(info) = self.host.plugins().find(|info| info.id == plugin).cloned() else {
            return;
        };
        let schema = info.source.unwrap_or_default();
        let mut fields = schema_fields(&schema);
        fields.push(Field {
            id: "name".to_string(),
            label: "Name".to_string(),
            hint: format!("For searches, as in in:{plugin}"),
            ..Field::default()
        });
        let title = format!("Add a source: {}", info.name);
        let done = Done::Source(plugin.to_string());
        self.show_form(title, "Add", done, None, fields, window, cx);
    }

    fn form_focus(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        if let Some(Overlay::Form(form)) = &mut self.overlay {
            let at = form
                .fields
                .iter()
                .position(|field| field.input.as_ref() == Some(input));
            if let Some(at) = at.filter(|at| *at != form.active) {
                form.active = at;
                form.suggestions.clear();
                form.picked = None;
                cx.notify();
            }
        }
    }

    /// Ask what the values lead to, and what can follow in the active field.
    pub(super) fn form_changed(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.counter += 1;
        let turn = self.counter;
        let known = self.host.catalog();
        let Some(Overlay::Form(form)) = &mut self.overlay else {
            return;
        };
        let values = form.values(cx);
        let item = form.item.as_deref();
        form.suggesting.cancel();
        form.turn = turn;
        form.picked = None;
        let Some(field) = form.fields.get(form.active) else {
            return;
        };
        match &form.done {
            Done::Action(action) => {
                form.outlook = self.host.outlook(item, action, &values);
                if matches!(field.field.kind, FieldKind::Pick | FieldKind::Folder) {
                    let send = self.news.clone();
                    form.suggesting =
                        self.host
                            .suggest(item, action, &field.field.id, &values, move |event| {
                                if let Event::Item(suggestions) = event {
                                    let _ = send.send(News::Suggested(turn, suggestions));
                                }
                            });
                } else {
                    form.suggestions.clear();
                }
            }
            Done::Tags(_) => {
                let text = field.text(cx);
                let word = text.rsplit(' ').next().unwrap_or("").to_lowercase();
                let have = text.split_whitespace().collect::<Vec<_>>();
                let mut counts = std::collections::BTreeMap::<&str, usize>::new();
                for tag in known.entries.iter().flat_map(|entry| &entry.item.tags) {
                    if tag.to_lowercase().contains(&word) && !have.contains(&tag.as_str()) {
                        *counts.entry(tag).or_default() += 1;
                    }
                }
                let mut tags = counts.into_iter().collect::<Vec<_>>();
                tags.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
                form.suggestions = tags
                    .into_iter()
                    .take(8)
                    .map(|(tag, count)| Suggestion {
                        value: tag.to_string(),
                        about: format!("{count} items"),
                        ..Suggestion::default()
                    })
                    .collect();
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Form(form)) = &mut self.overlay else {
            return;
        };
        let Some(value) = form.suggestions.get(at).map(|one| one.value.clone()) else {
            return;
        };
        let tags = matches!(form.done, Done::Tags(_));
        let active = form.active;
        let text = form.fields[active].text(cx);
        let value = if tags {
            let before = text.rfind(' ').map_or("", |at| &text[..=at]);
            format!("{before}{value} ")
        } else {
            value
        };
        form.fields[active].set(&value, window, cx);
        self.form_changed(window, cx);
        self.apply_focus(window, cx);
    }

    pub(super) fn turn_field(
        &mut self,
        at: usize,
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Overlay::Form(form)) = &mut self.overlay {
            form.active = at;
            form.fields[at].turn(by);
        }
        self.form_changed(window, cx);
        self.apply_focus(window, cx);
    }

    /// `false` lets the text field have the key.
    pub(super) fn form_key(
        &mut self,
        command: Option<Command>,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Overlay::Form(form)) = &mut self.overlay else {
            return false;
        };
        let plain = chord.mods == navgator_core::command::Mods::default();
        let typed = form.input().is_some();
        let (active, picked) = (form.active, form.picked);
        let count = form.suggestions.len();
        match (command, chord.key.as_str()) {
            (Some(Command::Confirm), _) => match picked {
                Some(at) => self.accept(at, window, cx),
                None => self.submit(window, cx),
            },
            (_, "down") if plain && count > 0 => {
                form.picked = Some(form.picked.map_or(0, |at| (at + 1) % count));
            }
            (_, "up") if plain && form.picked.is_some() => {
                form.picked = form.picked.and_then(|at| at.checked_sub(1));
            }
            // Tab takes what is offered, else it goes to the next field.
            (Some(Command::Accept), _) if picked.is_some() => {
                self.accept(picked.unwrap_or(0), window, cx);
            }
            (Some(Command::Accept), _) | (_, "down") => {
                form.walk(1, cx);
                self.form_changed(window, cx);
                self.apply_focus(window, cx);
            }
            (Some(Command::PreviousPane), _) | (_, "up") => {
                form.walk(-1, cx);
                self.form_changed(window, cx);
                self.apply_focus(window, cx);
            }
            (_, "left") if !typed => self.turn_field(active, -1, window, cx),
            (_, "right" | "space") if !typed => self.turn_field(active, 1, window, cx),
            // App keys sleep while a form is open; the field has its own.
            _ => return !typed,
        }
        cx.notify();
        true
    }
}

/// Fields from a JSON schema: texts, numbers, switches, choices and lists.
fn schema_fields(schema: &Value) -> Vec<Field> {
    let required = |key: &str| {
        schema["required"]
            .as_array()
            .is_some_and(|all| all.iter().any(|one| one == key))
    };
    let properties = schema["properties"].as_object();
    let mut fields = properties
        .into_iter()
        .flatten()
        // The app asks for these itself.
        .filter(|(key, _)| !matches!(key.as_str(), "plugin" | "name" | "off"))
        .map(|(key, schema)| {
            let text = |name: &str| schema[name].as_str().map(str::to_string);
            let default = match &schema["default"] {
                Value::Null => String::new(),
                Value::String(text) => text.clone(),
                Value::Array(all) => all
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", "),
                other => other.to_string(),
            };
            let choices = schema["enum"].as_array().map(|all| {
                all.iter()
                    .filter_map(Value::as_str)
                    .map(|value| Suggestion {
                        value: value.to_string(),
                        ..Suggestion::default()
                    })
                    .collect::<Vec<_>>()
            });
            Field {
                id: key.clone(),
                label: text("title").unwrap_or_else(|| key.replace('_', " ")),
                hint: text("description").unwrap_or_default(),
                value: default,
                required: required(key),
                kind: match (choices, schema["type"].as_str()) {
                    (Some(choices), _) => FieldKind::Choice(choices),
                    (None, Some("boolean")) => FieldKind::Switch,
                    _ => FieldKind::Text,
                },
                only: None,
                takes: Vec::new(),
            }
        })
        .collect::<Vec<_>>();
    fields.sort_by_key(|field| !field.required);
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schema_becomes_fields() {
        let schema = serde_json::json!({
            "required": ["path"],
            "properties": {
                "depth": { "type": "integer", "default": 4 },
                "hide": { "type": "array", "default": ["a", "b"] },
                "name": { "type": "string" },
                "path": { "type": "string", "title": "Folder", "description": "Such as ~/code" },
                "show": { "enum": ["mine", "all"] },
                "deep": { "type": "boolean" }
            }
        });
        let fields = schema_fields(&schema);
        assert_eq!(fields[0].label, "Folder");
        assert!(fields[0].required && fields[0].hint.contains("~/code"));
        let field = |id: &str| fields.iter().find(|field| field.id == id).expect(id);
        assert_eq!(field("depth").value, "4");
        assert_eq!(field("hide").value, "a, b");
        assert_eq!(field("deep").kind, FieldKind::Switch);
        assert!(matches!(&field("show").kind, FieldKind::Choice(all) if all.len() == 2));
        assert!(!fields.iter().any(|field| field.id == "name"));
    }
}
