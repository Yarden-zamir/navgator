//! The fields of every form with their values: those of an action, of the
//! create sheet and of the settings. All of them take the same keys.

use super::{
    filled::{Did, Filled},
    plan::{is_switch, Plan, Shape},
    recorder::{Ask, IN_FORMS},
    suggest::Suggestions,
    words::{join_list, join_words, split_list, split_words},
};
use crate::components::input;
use gpui::{
    prelude::*, App, Context, Entity, EntityId, ScrollHandle, SharedString, Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use navgator_core::{
    command::{Chord, Command, Mods, Where},
    plugin::Values,
};
use serde_json::{json, Map, Value};
use std::{cell::Cell, rc::Rc};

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
    pub(super) fn turn(&mut self, by: isize) {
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
    pub(super) fn next(&mut self) {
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
    pub(super) fn walk(&mut self, by: isize, cx: &App) {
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

    pub(super) fn go_into(&mut self, input: EntityId) -> bool {
        let is = |field: &Field| field.input.as_ref().map(Entity::entity_id) == Some(input);
        let at = self.all.iter().position(is);
        let new = at.filter(|at| *at != self.active);
        if let Some(at) = new {
            self.active = at;
            self.asks = None;
        }
        new.is_some()
    }

    /// What Enter does now when it does not send the form.
    pub fn enters(&self) -> Option<&'static str> {
        let shape = self.field().map(|field| &field.plan.shape);
        match shape {
            _ if self.suggestions.picked.is_some() => Some("Take it"),
            Some(Shape::Keys) => Some("Record a key"),
            Some(Shape::Press) => Some("Try it"),
            _ => None,
        }
    }

    /// Where the key of the button that sends the form counts: nowhere while
    /// Enter does something else.
    pub fn sends(&self) -> &'static [Where] {
        match self.asks.is_none() && self.enters().is_none() {
            true => IN_FORMS,
            false => &[],
        }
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
