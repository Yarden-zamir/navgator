//! The fields of every form: those of an action, of the create sheet and of
//! the settings. They come from a plugin, from a JSON schema or are made by
//! hand, and all of them take the same keys.

use super::{
    recorder::Ask,
    suggest::Suggestions,
    words::{join_list, join_words, split_list, split_words},
};
use crate::components::input;
use gpui::{
    prelude::*, App, Context, Entity, EntityId, ScrollHandle, SharedString, Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use navgator_core::{
    command::{Chord, Command, Mods},
    plugin::{self, FieldKind, Values},
};
use serde_json::{json, Map, Value};
use std::{cell::Cell, rc::Rc};

/// A value and its name.
pub type Pair = (Value, SharedString);

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    Text,
    /// A search, with completions.
    Query,
    /// A program and its arguments.
    Words,
    /// Names with commas between them.
    List,
    Number,
    /// One of a few, side by side. A switch is one with two.
    One(Vec<Pair>),
    /// Any of a few.
    Many(Vec<Pair>),
    /// A text, or one of the signs to choose from.
    Icon,
    /// Keys, recorded one after the other.
    Keys,
    /// No value but something to do now.
    Press,
}

/// What a field is before it has a value.
#[derive(Clone, Debug)]
pub struct Plan {
    pub key: String,
    pub label: SharedString,
    pub hint: SharedString,
    pub required: bool,
    /// Its plugin has values for it while the user types.
    pub suggests: bool,
    pub shape: Shape,
    /// What holds without a value.
    pub default: Value,
    /// Stands in the empty text field.
    pub empty: SharedString,
    /// The field counts only while another one has this value.
    pub only: Option<(String, String)>,
    /// The text can hold values of the item, such as `{path}`.
    pub inserts: bool,
}

/// Starts the key of a field that the form needs for itself. Its value goes
/// nowhere.
const OWN: char = '#';

impl Plan {
    pub fn new(key: &str, label: impl Into<SharedString>, shape: Shape) -> Self {
        Self {
            key: key.to_string(),
            label: label.into(),
            hint: SharedString::default(),
            required: false,
            suggests: false,
            shape,
            default: Value::Null,
            empty: SharedString::default(),
            only: None,
            inserts: false,
        }
    }

    pub fn only(mut self, other: &str, value: &str) -> Self {
        self.only = Some((other.to_string(), value.to_string()));
        self
    }

    pub fn inserts(mut self) -> Self {
        self.inserts = true;
        self
    }

    fn is_own(&self) -> bool {
        self.key.starts_with(OWN)
    }

    /// The field that a plugin wants for an action.
    pub fn of(field: &plugin::Field) -> Self {
        let shape = match &field.kind {
            FieldKind::Choice(all) => Shape::One(
                all.iter()
                    .map(|one| {
                        let label = match one.label.as_str() {
                            "" => one.value.clone(),
                            label => label.to_string(),
                        };
                        (json!(one.value), label.into())
                    })
                    .collect(),
            ),
            FieldKind::Switch => on_off(),
            _ => Shape::Text,
        };
        Self {
            required: field.required,
            suggests: matches!(field.kind, FieldKind::Pick | FieldKind::Folder),
            only: field.only.clone(),
            hint: field.hint.clone().into(),
            ..Self::new(&field.id, field.label.clone(), shape)
        }
    }

    pub fn hint(mut self, hint: impl Into<SharedString>) -> Self {
        self.hint = hint.into();
        self
    }

    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
}

pub fn on_off() -> Shape {
    Shape::One(vec![
        (json!(true), "On".into()),
        (json!(false), "Off".into()),
    ])
}

pub struct Field {
    pub plan: Plan,
    /// `None` for a choice, whose value is in `value`.
    pub input: Option<Entity<InputState>>,
    pub value: Value,
    /// The choice that the arrow keys are at, for `Many`.
    pub at: usize,
    /// What it gave before the user touched it.
    before: Value,
}

pub struct Fields {
    pub all: Vec<Field>,
    pub active: usize,
    pub suggestions: Suggestions,
    /// Keys of fields, and what their plugin says is wrong with them.
    pub wrong: Vec<(String, String)>,
    /// The user tried to send it, so say what is missing.
    pub tried: bool,
    /// The recorder of a `Keys` field, while it waits for something.
    pub asks: Option<Ask>,
    /// What the fields scroll in.
    pub scroll: ScrollHandle,
    /// The keys went to another field, which may be out of sight.
    pub(super) follow: Rc<Cell<bool>>,
    _changes: Vec<Subscription>,
}

/// What the user did with a field, by key or by mouse.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    /// The text field has the key.
    Text,
    Nothing,
    /// The text of a field changed.
    Changed,
    /// A click into this text field.
    Into(EntityId),
    /// To the next field, or to the one before.
    Go(isize),
    /// Another value of a choice.
    Turn(usize, isize),
    /// This one of many goes in or out.
    Flip(usize, usize),
    /// Space, on a choice.
    Next(usize),
    /// Put this text into the field.
    Insert(usize, String),
    /// Take a key out of the field.
    Drop(usize, usize),
    /// Take this suggestion.
    Accept(usize),
    /// Do what the field is for.
    Press(usize),
    Submit,
}

/// Something with a form. It gets one behavior for keys and mouse.
pub trait Filled: Sized + 'static {
    fn fields(&mut self) -> Option<&mut Fields>;
    /// Ask what the values lead to and what can follow. `changed` is false when
    /// only the keyboard went to another field.
    fn ask(&mut self, changed: bool, window: &mut Window, cx: &mut Context<Self>);
    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>);
    /// Give the keyboard to the active field.
    fn refocus(&mut self, window: &mut Window, cx: &mut Context<Self>);
    fn press(&mut self, _at: usize, _: &mut Window, _: &mut Context<Self>) {}

    fn accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(fields) = self.fields() {
            let one = fields.suggestions.all.get(at);
            if let Some(value) = one.map(|one| one.value.clone()) {
                fields.set_text(fields.active, &value, window, cx);
            }
        }
        self.ask(true, window, cx);
        self.refocus(window, cx);
    }

    /// `false` lets the text field have the key.
    fn did(&mut self, did: Did, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(fields) = self.fields() else {
            return false;
        };
        let mut changed = true;
        match did {
            Did::Text => return false,
            Did::Nothing => {
                cx.notify();
                return true;
            }
            Did::Changed => {
                self.ask(true, window, cx);
                return true;
            }
            Did::Into(input) => {
                if fields.go_into(input) {
                    self.ask(false, window, cx);
                }
                return true;
            }
            Did::Accept(at) => {
                self.accept(at, window, cx);
                return true;
            }
            Did::Submit => {
                self.submit(window, cx);
                return true;
            }
            Did::Press(at) => {
                fields.active = at;
                self.press(at, window, cx);
                cx.notify();
                return true;
            }
            Did::Go(by) => {
                fields.walk(by, cx);
                changed = false;
            }
            Did::Turn(at, by) => {
                fields.active = at;
                fields.all[at].turn(by);
            }
            Did::Flip(at, index) => {
                fields.active = at;
                fields.all[at].flip(index);
            }
            Did::Next(at) => fields.all[at].next(),
            Did::Insert(at, text) => {
                fields.active = at;
                let now = fields.all[at].text(cx);
                let gap = !now.is_empty() && !now.ends_with([' ', '/', '=', '"', '\'']);
                let gap = if gap && fields.all[at].plan.shape == Shape::Words {
                    " "
                } else {
                    ""
                };
                fields.set_text(at, &format!("{now}{gap}{text}"), window, cx);
            }
            Did::Drop(at, index) => {
                fields.active = at;
                if let Some(keys) = fields.all[at].value.as_array_mut() {
                    if index < keys.len() {
                        keys.remove(index);
                    }
                }
            }
        }
        self.ask(changed, window, cx);
        self.refocus(window, cx);
        true
    }
}

pub type Hear = Rc<dyn Fn(Did, &mut Window, &mut App)>;

/// Brings what the mouse does with a field to its form.
pub fn hear<T: Filled>(cx: &Context<T>) -> Hear {
    let this = cx.weak_entity();
    Rc::new(move |did, window, cx| {
        // Without its form, a field is gone.
        let _ = this.update(cx, |this, cx| this.did(did, window, cx));
    })
}

/// The type in a schema. An optional value has `null` beside it.
fn kind(schema: &Value) -> (&str, bool) {
    match &schema["type"] {
        Value::Array(all) => {
            let some = all.iter().filter_map(Value::as_str);
            let first = some.clone().find(|kind| *kind != "null");
            (first.unwrap_or(""), some.clone().any(|kind| kind == "null"))
        }
        kind => (kind.as_str().unwrap_or(""), false),
    }
}

fn sentence(key: &str) -> SharedString {
    let text = key.replace(['_', '-'], " ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()).into(),
        None => SharedString::default(),
    }
}

fn pairs(all: &Value) -> Option<Vec<Pair>> {
    let all = all.as_array()?.iter().filter(|value| !value.is_null());
    let name = |value: &Value| match value {
        Value::String(text) => sentence(text),
        other => other.to_string().into(),
    };
    Some(all.map(|value| (value.clone(), name(value))).collect())
}

/// Fields for the properties of an object. The required ones come first.
pub fn plans(schema: &Value) -> Vec<Plan> {
    let required = |key: &str| {
        let all = schema["required"].as_array();
        all.is_some_and(|all| all.iter().any(|one| one == key))
    };
    let properties = schema["properties"].as_object().into_iter().flatten();
    let mut plans = properties
        // The page asks for these itself.
        .filter(|(key, _)| !matches!(key.as_str(), "plugin" | "name" | "off"))
        .map(|(key, part)| {
            let text = |name: &str| part[name].as_str().map(str::to_string);
            let (kind, optional) = kind(part);
            let shape = match (pairs(&part["enum"]), kind) {
                (Some(mut all), _) => {
                    if part["default"].is_null() && !required(key) {
                        all.insert(0, (Value::Null, "Not set".into()));
                    }
                    Shape::One(all)
                }
                (None, "boolean") if optional => Shape::One(vec![
                    (Value::Null, "Not set".into()),
                    (json!(true), "Yes".into()),
                    (json!(false), "No".into()),
                ]),
                (None, "boolean") => on_off(),
                (None, "integer" | "number") => Shape::Number,
                (None, "array") => match pairs(&part["items"]["enum"]) {
                    Some(all) => Shape::Many(all),
                    None => Shape::List,
                },
                _ => Shape::Text,
            };
            Plan {
                label: text("title").map_or_else(|| sentence(key), Into::into),
                hint: text("description").unwrap_or_default().into(),
                required: required(key),
                suggests: part["suggest"] == true,
                default: part["default"].clone(),
                ..Plan::new(key, "", shape)
            }
        })
        .collect::<Vec<_>>();
    plans.sort_by_key(|plan| !plan.required);
    plans
}

fn texts(value: &Value) -> Vec<String> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(Value::as_str).map(str::to_string).collect()
}

/// How a value reads in the text field of this shape.
fn shown(shape: &Shape, value: &Value) -> String {
    match (shape, value) {
        (_, Value::Null) => String::new(),
        (Shape::Words, value) => join_words(&texts(value)),
        (_, Value::Array(_)) => join_list(&texts(value)),
        (_, Value::String(text)) => text.clone(),
        (_, other) => other.to_string(),
    }
}

/// A value as the text that an action gets.
fn word(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Off is the same as nothing.
pub fn is_switch(all: &[Pair]) -> bool {
    all.len() == 2 && all[0].0 == true && all[1].0 == false
}

impl Field {
    pub fn text(&self, cx: &App) -> String {
        let input = self.input.as_ref();
        input.map_or_else(String::new, |input| input.read(cx).value().to_string())
    }

    /// `Null` when the default holds, so that the config stays short.
    pub fn now(&self, cx: &App) -> Value {
        let value = if self.input.is_some() {
            let text = self.text(cx);
            let text = text.trim();
            match self.plan.shape {
                _ if text.is_empty() => Value::Null,
                Shape::Words => json!(split_words(text)),
                Shape::List => json!(split_list(text)),
                // A wrong number stays as it is, and the plugin says why.
                Shape::Number => serde_json::from_str(text).unwrap_or_else(|_| json!(text)),
                _ => json!(text),
            }
        } else {
            self.value.clone()
        };
        if value == self.plan.default {
            Value::Null
        } else {
            value
        }
    }

    /// As the text that an action gets.
    fn word(&self, cx: &App) -> String {
        match self.input {
            Some(_) => self.text(cx),
            None => word(&self.value),
        }
    }

    pub fn is_missing(&self, cx: &App) -> bool {
        self.plan.required && self.now(cx).is_null()
    }

    /// The user gave it another value.
    pub fn is_edited(&self, cx: &App) -> bool {
        self.now(cx) != self.before
    }

    pub fn control(&self) -> Option<Input> {
        self.input.as_ref().map(input)
    }

    /// Left and right in a choice.
    fn turn(&mut self, by: isize) {
        let step = |at: usize, count: usize| {
            (at as isize + by).clamp(0, count.saturating_sub(1) as isize) as usize
        };
        match &self.plan.shape {
            Shape::One(all) if !all.is_empty() => {
                let at = all.iter().position(|(value, _)| *value == self.value);
                self.value = all[step(at.unwrap_or(0), all.len())].0.clone();
            }
            Shape::Many(all) => self.at = step(self.at, all.len()),
            _ => {}
        }
    }

    /// The next one, and round at the end.
    fn next(&mut self) {
        match &self.plan.shape {
            Shape::Many(_) => self.flip(self.at),
            Shape::One(all) if !all.is_empty() => {
                let at = all.iter().position(|(value, _)| *value == self.value);
                self.value = all[at.map_or(0, |at| (at + 1) % all.len())].0.clone();
            }
            _ => {}
        }
    }

    /// Take one of `Many` in or out. They keep the order of the schema.
    pub fn flip(&mut self, at: usize) {
        let Shape::Many(all) = &self.plan.shape else {
            return;
        };
        self.at = at;
        let have = self.value.as_array().cloned().unwrap_or_default();
        let new = all.iter().enumerate();
        let new = new.filter(|(index, (value, _))| have.contains(value) != (*index == at));
        self.value = new.map(|(_, (value, _))| value.clone()).collect();
    }
}

impl Fields {
    pub fn new<T: Filled>(
        plans: Vec<Plan>,
        given: &Map<String, Value>,
        scroll: ScrollHandle,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Self {
        let mut fields = Self {
            all: Vec::new(),
            active: 0,
            suggestions: Suggestions::default(),
            wrong: Vec::new(),
            tried: false,
            asks: None,
            scroll,
            follow: Rc::default(),
            _changes: Vec::new(),
        };
        for plan in plans {
            fields.add(plan, given, None, window, cx);
        }
        fields
    }

    /// `input` is a text field that was there before, for a form that changes
    /// around it.
    pub fn add<T: Filled>(
        &mut self,
        plan: Plan,
        given: &Map<String, Value>,
        input: Option<Entity<InputState>>,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        let given = given.get(&plan.key).cloned().unwrap_or(Value::Null);
        let types = matches!(
            plan.shape,
            Shape::Text | Shape::Query | Shape::Words | Shape::List | Shape::Number | Shape::Icon
        );
        let input = input.or_else(|| {
            types.then(|| {
                let empty = match shown(&plan.shape, &plan.default) {
                    text if text.is_empty() => plan.empty.to_string(),
                    text => format!("{text}, if you leave it empty"),
                };
                cx.new(|cx| {
                    let mut input = InputState::new(window, cx).placeholder(empty);
                    // Unlike a default value, this puts the cursor behind it.
                    input.set_value(shown(&plan.shape, &given), window, cx);
                    input
                })
            })
        });
        if let Some(input) = &input {
            self._changes.push(
                cx.subscribe_in(input, window, |this, input, event, window, cx| {
                    let did = match event {
                        InputEvent::Change => Did::Changed,
                        InputEvent::Focus => Did::Into(input.entity_id()),
                        _ => return,
                    };
                    this.did(did, window, cx);
                }),
            );
        }
        let nothing = given.is_null() && plan.default.is_null();
        let value = match &plan.shape {
            Shape::One(all) if nothing => {
                // A switch without a word is off, and any other choice without
                // a "not set" is its first one.
                let has = |wanted: &Value| all.iter().any(|(value, _)| value == wanted);
                match all.first() {
                    _ if has(&Value::Null) => Value::Null,
                    _ if is_switch(all) => json!(false),
                    first => first.map_or(Value::Null, |(value, _)| value.clone()),
                }
            }
            _ if given.is_null() => plan.default.clone(),
            _ => given,
        };
        let mut field = Field {
            plan,
            input,
            value,
            at: 0,
            before: Value::Null,
        };
        let chosen = matches!(&field.plan.shape, Shape::One(all) if !is_switch(all)) && nothing;
        if !chosen {
            field.before = field.now(cx);
        }
        self.all.push(field);
    }

    pub fn field(&self) -> Option<&Field> {
        self.all.get(self.active)
    }

    pub fn input(&self) -> Option<Entity<InputState>> {
        self.field()?.input.clone()
    }

    fn find(&self, key: &str) -> Option<&Field> {
        self.all.iter().find(|field| field.plan.key == key)
    }

    /// Put a text into a field, or a choice to this value.
    pub fn set_text(&mut self, at: usize, text: &str, window: &mut Window, cx: &mut App) {
        let field = &mut self.all[at];
        match &field.input {
            Some(input) => {
                let text = text.to_string();
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
            None => match &field.plan.shape {
                Shape::One(all) => {
                    let known = all.iter().find(|(value, _)| word(value) == text);
                    if let Some((value, _)) = known {
                        field.value = value.clone();
                    }
                }
                _ => field.value = json!(text),
            },
        }
    }

    pub fn fill(&mut self, values: &Values, window: &mut Window, cx: &mut App) {
        for at in 0..self.all.len() {
            if let Some(value) = values.get(&self.all[at].plan.key) {
                self.set_text(at, value, window, cx);
            }
        }
    }

    /// The field counts only while another one has a certain value.
    pub fn shows(&self, at: usize, cx: &App) -> bool {
        let Some((other, wanted)) = &self.all[at].plan.only else {
            return true;
        };
        self.find(other)
            .is_some_and(|field| field.word(cx) == *wanted)
    }

    /// The values as texts, for an action.
    pub fn values(&self, cx: &App) -> Values {
        let fields = self.all.iter().filter(|field| !field.plan.is_own());
        fields
            .map(|field| (field.plan.key.clone(), field.word(cx)))
            .collect()
    }

    /// Change what the user edited in an entry of the config, and nothing else.
    pub fn patch(&self, entry: &mut Map<String, Value>, cx: &App) {
        for (at, field) in self.all.iter().enumerate() {
            let key = &field.plan.key;
            if field.plan.is_own() || matches!(field.plan.shape, Shape::Keys | Shape::Press) {
                continue;
            }
            if !self.shows(at, cx) {
                // The user chose something else in its place.
                let other = field.plan.only.as_ref();
                let other = other.and_then(|(other, _)| self.find(other));
                if other.is_some_and(|other| other.is_edited(cx)) {
                    entry.remove(key);
                }
                continue;
            }
            if !field.is_edited(cx) {
                continue;
            }
            let off = matches!(&field.plan.shape, Shape::One(all) if is_switch(all))
                && field.plan.default.is_null();
            match field.now(cx) {
                Value::Null => entry.remove(key),
                Value::Bool(false) if off => entry.remove(key),
                value => entry.insert(key.clone(), value),
            };
        }
    }

    pub fn wrong(&self, at: usize, cx: &App) -> Option<SharedString> {
        let field = &self.all[at];
        let told = self.wrong.iter().find(|(key, _)| *key == field.plan.key);
        if let Some((_, text)) = told {
            return Some(text.clone().into());
        }
        let missing = self.tried && field.is_missing(cx);
        missing.then(|| format!("{} is missing", field.plan.label).into())
    }

    /// Everything that it needs is there. Else go to the first gap.
    pub fn check(&mut self, cx: &App) -> bool {
        self.tried = true;
        let gap =
            (0..self.all.len()).find(|&at| self.shows(at, cx) && self.wrong(at, cx).is_some());
        if let Some(gap) = gap {
            self.active = gap;
            self.follow.set(true);
        }
        gap.is_none()
    }

    /// The next field that shows, and round at the end.
    fn walk(&mut self, by: isize, cx: &App) {
        let count = self.all.len() as isize;
        let mut at = self.active as isize;
        for _ in 0..count {
            at = (at + by).rem_euclid(count);
            if self.shows(at as usize, cx) {
                break;
            }
        }
        self.active = at as usize;
        self.asks = None;
        self.follow.set(true);
    }

    fn go_into(&mut self, input: EntityId) -> bool {
        let is = |field: &Field| field.input.as_ref().map(Entity::entity_id) == Some(input);
        let at = self.all.iter().position(is);
        let new = at.filter(|at| *at != self.active);
        if let Some(at) = new {
            self.active = at;
            self.asks = None;
        }
        new.is_some()
    }

    /// What a key does in a form. The same everywhere.
    pub fn key(&mut self, command: Option<Command>, chord: &Chord) -> Did {
        let plain = chord.mods == Mods::default();
        let at = self.active;
        let picked = self.suggestions.picked;
        let Some(field) = self.all.get(at) else {
            return match command {
                Some(Command::Confirm) => Did::Submit,
                _ => Did::Nothing,
            };
        };
        let types = field.input.is_some();
        let does = matches!(field.plan.shape, Shape::Keys | Shape::Press);
        match (command, chord.key.as_str()) {
            (Some(Command::Confirm | Command::Accept), _) if picked.is_some() => {
                Did::Accept(picked.unwrap_or(0))
            }
            (Some(Command::Confirm), _) if does => Did::Press(at),
            (Some(Command::Confirm), _) => Did::Submit,
            (Some(Command::Accept), _) => Did::Go(1),
            (Some(Command::PreviousPane), _) => Did::Go(-1),
            (_, "down" | "up") if plain => {
                let by = if chord.key == "down" { 1 } else { -1 };
                match self.suggestions.step(by) {
                    true => Did::Nothing,
                    false => Did::Go(by),
                }
            }
            // The signs stand side by side.
            (_, "left" | "right")
                if plain && picked.is_some() && field.plan.shape == Shape::Icon =>
            {
                let by = if chord.key == "right" { 1 } else { -1 };
                self.suggestions.step(by);
                Did::Nothing
            }
            _ if types => Did::Text,
            (_, "left") if plain => Did::Turn(at, -1),
            (_, "right") if plain => Did::Turn(at, 1),
            (_, "space") if plain && does => Did::Press(at),
            (_, "space") if plain => Did::Next(at),
            (_, "backspace") if plain && field.plan.shape == Shape::Keys => {
                let count = field.value.as_array().map_or(0, Vec::len);
                match count.checked_sub(1) {
                    Some(last) => Did::Drop(at, last),
                    None => Did::Nothing,
                }
            }
            // The keys of the app sleep while a form is open.
            _ => Did::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_schema_becomes_fields() {
        let schema = json!({
            "required": ["path"],
            "properties": {
                "depth": { "type": ["integer", "null"], "default": null },
                "hide": { "type": "array", "items": { "type": "string" } },
                "name": { "type": "string" },
                "path": { "type": "string", "title": "Folder", "suggest": true },
                "show": {
                    "type": "array",
                    "items": { "enum": ["mine", "not_mine"] },
                    "default": ["mine"]
                },
                "size": { "enum": ["big", "small"] },
                "deep": { "type": "boolean" }
            }
        });
        let plans = plans(&schema);
        assert_eq!(plans[0].label, "Folder");
        assert!(plans[0].required && plans[0].suggests);
        let shape = |key: &str| {
            let plan = plans.iter().find(|plan| plan.key == key);
            plan.map(|plan| plan.shape.clone())
        };
        assert_eq!(shape("name"), None);
        assert_eq!(shape("depth"), Some(Shape::Number));
        assert_eq!(shape("hide"), Some(Shape::List));
        assert_eq!(shape("deep"), Some(on_off()));
        let Some(Shape::Many(all)) = shape("show") else {
            panic!("any of a few");
        };
        assert_eq!(all[1].1, "Not mine");
        assert!(matches!(shape("size"), Some(Shape::One(all)) if all[0].0.is_null()));
    }

    #[test]
    fn many_keep_their_order() {
        let pairs = ["a", "b", "c"]
            .map(|name| (json!(name), name.into()))
            .to_vec();
        let mut field = Field {
            plan: Plan::new("show", "Show", Shape::Many(pairs)),
            input: None,
            value: json!(["c"]),
            at: 0,
            before: Value::Null,
        };
        field.flip(0);
        assert_eq!(field.value, json!(["a", "c"]));
        field.flip(2);
        assert_eq!(field.value, json!(["a"]));
        field.turn(-1);
        assert_eq!(field.at, 1);
    }
}
