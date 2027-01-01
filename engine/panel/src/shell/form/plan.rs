//! What a field is before it has a value: made by hand or wanted by a plugin.

use gpui::SharedString;
use navgator_core::plugin::{self, FieldKind, Suggestion};
use serde_json::{json, Value};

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
    /// A number that the arrow keys change.
    Step {
        least: i64,
        most: i64,
        by: i64,
    },
    /// One of a few, side by side. A switch is one with two.
    One(Vec<Pair>),
    /// Any of a few.
    Many(Vec<Pair>),
    /// A text, or one of the signs to choose from.
    Icon,
    /// Keys of an action, recorded one after the other.
    Keys,
    /// Any keys as the value itself. None of them has to be free.
    Pressed,
    /// Some of what the plugin offers, found by typing.
    Picked,
    /// No value but something to do now.
    Press,
}

/// Stands for no limit of a step.
pub const ENDLESS: i64 = 1_000_000_000;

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
    /// So many of a choice stand in one line. 0 is all of them.
    pub columns: usize,
    /// What holds without a value.
    pub default: Value,
    /// What a number has to be: whole, and not below or above these.
    pub limits: (bool, Option<f64>, Option<f64>),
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
            columns: 0,
            default: Value::Null,
            limits: (false, None, None),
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

    /// Why this value is none for the field.
    pub(super) fn refuses(&self, value: &Value) -> Option<String> {
        let (whole, least, most) = match self.shape {
            _ if value.is_null() => return None,
            Shape::Step { least, most, .. } => {
                let limit = |limit: i64| (limit.abs() != ENDLESS).then_some(limit as f64);
                (true, limit(least), limit(most))
            }
            Shape::Number => self.limits,
            _ => return None,
        };
        let fits = value.as_f64().is_some_and(|number| {
            (!whole || number.fract() == 0.)
                && least.is_none_or(|least| number >= least)
                && most.is_none_or(|most| number <= most)
        });
        let from = least.map_or(String::new(), |least| format!(" from {least}"));
        let to = most.map_or(String::new(), |most| format!(" up to {most}"));
        let what = if whole { "whole number" } else { "number" };
        (!fits).then(|| format!("This has to be a {what}{from}{to}"))
    }

    pub(super) fn is_own(&self) -> bool {
        self.key.starts_with(OWN)
    }

    /// The field that a plugin wants for an action.
    pub fn of(field: &plugin::Field) -> Self {
        let pair = |one: &Suggestion| {
            let label = if one.label.is_empty() { &one.value } else { &one.label };
            (json!(one.value), label.clone().into())
        };
        let shape = match &field.kind {
            FieldKind::Choice(all) => Shape::One(all.iter().map(pair).collect()),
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
    Shape::One(vec![(json!(true), "On".into()), (json!(false), "Off".into())])
}

/// Off is the same as nothing.
pub fn is_switch(all: &[Pair]) -> bool {
    all.len() == 2 && all[0].0 == true && all[1].0 == false
}
