//! The form of an editor: fields from a JSON schema or made by hand, and the
//! values that go into the config.

use super::{
    words::{join_list, join_words, split_list, split_words},
    Page,
};
use crate::components::input;
use gpui::{prelude::*, App, Context, Entity, SharedString, Subscription, Window};
use gpui_component::input::{Input, InputEvent, InputState};
use navgator_core::plugin::Suggestion;
use serde_json::{json, Map, Value};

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
}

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
}

pub struct Fields {
    pub all: Vec<Field>,
    pub active: usize,
    pub suggestions: Vec<Suggestion>,
    pub picked: Option<usize>,
    /// The user tried to save, so say what is missing.
    pub tried: bool,
    _changes: Vec<Subscription>,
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
                key: key.clone(),
                label: text("title").map_or_else(|| sentence(key), Into::into),
                hint: text("description").unwrap_or_default().into(),
                required: required(key),
                suggests: part["suggest"] == true,
                shape,
                default: part["default"].clone(),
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

    pub fn wrong(&self, tried: bool, cx: &App) -> Option<SharedString> {
        let missing = tried && self.plan.required && self.now(cx).is_null();
        missing.then(|| format!("{} is missing", self.plan.label).into())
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
    pub fn new(
        plans: Vec<Plan>,
        now: &Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Page>,
    ) -> Self {
        let mut changes = Vec::new();
        let all = plans
            .into_iter()
            .map(|plan| {
                let given = now.get(&plan.key).cloned().unwrap_or(Value::Null);
                let picks = matches!(plan.shape, Shape::One(_) | Shape::Many(_));
                let input = (!picks).then(|| {
                    let empty = match shown(&plan.shape, &plan.default) {
                        text if text.is_empty() => String::new(),
                        text => format!("{text}, if you leave it empty"),
                    };
                    let input = cx.new(|cx| {
                        let mut input = InputState::new(window, cx).placeholder(empty);
                        input.set_value(shown(&plan.shape, &given), window, cx);
                        input
                    });
                    changes.push(cx.subscribe_in(
                        &input,
                        window,
                        |this, input, event, window, cx| match event {
                            InputEvent::Change => this.field_changed(window, cx),
                            InputEvent::Focus => this.field_focus(input, window, cx),
                            _ => {}
                        },
                    ));
                    input
                });
                let value = match (&plan.shape, given) {
                    (Shape::One(all), Value::Null) if plan.default.is_null() => {
                        // A switch without a word is off.
                        let off = all.iter().find(|(value, _)| *value == false);
                        let unset = all.iter().any(|(value, _)| value.is_null());
                        off.filter(|_| !unset)
                            .map_or(Value::Null, |(value, _)| value.clone())
                    }
                    (_, Value::Null) => plan.default.clone(),
                    (_, given) => given,
                };
                Field {
                    plan,
                    input,
                    value,
                    at: 0,
                }
            })
            .collect();
        Self {
            all,
            active: 0,
            suggestions: Vec::new(),
            picked: None,
            tried: false,
            _changes: changes,
        }
    }

    pub fn field(&self) -> Option<&Field> {
        self.all.get(self.active)
    }

    pub fn input(&self) -> Option<Entity<InputState>> {
        self.field()?.input.clone()
    }

    /// The old values with those of the fields on top. What no field shows
    /// stays.
    pub fn values(&self, old: &Map<String, Value>, cx: &App) -> Map<String, Value> {
        let mut values = old.clone();
        for field in &self.all {
            match field.now(cx) {
                Value::Null => values.remove(&field.plan.key),
                Value::Bool(false) if field.plan.default.is_null() && is_switch(field) => {
                    values.remove(&field.plan.key)
                }
                value => values.insert(field.plan.key.clone(), value),
            };
        }
        values
    }

    /// Every required field has a value. Else go to the first gap.
    pub fn check(&mut self, cx: &App) -> bool {
        self.tried = true;
        let gap = self
            .all
            .iter()
            .position(|one| one.wrong(true, cx).is_some());
        if let Some(gap) = gap {
            self.active = gap;
        }
        gap.is_none()
    }

    /// The next field, and round at the end.
    pub fn walk(&mut self, by: isize) {
        let count = self.all.len().max(1) as isize;
        self.active = (self.active as isize + by).rem_euclid(count) as usize;
        self.suggestions.clear();
        self.picked = None;
    }

    pub fn turn(&mut self, by: isize) {
        if let Some(field) = self.all.get_mut(self.active) {
            field.turn(by);
        }
    }
}

/// Off is the same as nothing.
fn is_switch(field: &Field) -> bool {
    matches!(&field.plan.shape, Shape::One(all) if all.len() == 2 && all[0].0 == true)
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
        };
        field.flip(0);
        assert_eq!(field.value, json!(["a", "c"]));
        field.flip(2);
        assert_eq!(field.value, json!(["a"]));
        field.turn(-1);
        assert_eq!(field.at, 1);
    }
}
