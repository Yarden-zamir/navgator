//! The fields of every form with their values: those of an action, of the
//! create sheet and of the settings. All of them take the same keys.

// spec: docs/specs/forms.md

use super::{
    filled::{Did, Filled},
    plan::{is_switch, Plan, Shape},
    recorder::{Ask, IN_FORMS},
    suggest::Suggestions,
    words::{join_list, join_words, plain, split_list, split_words},
};
use crate::components::input;
use gpui::{
    prelude::*, px, App, Context, Entity, EntityId, ScrollHandle, SharedString, Subscription,
    Window,
};
use gpui_component::input::{InputEvent, InputState};
use navgator_core::{
    command::{Chord, Command, Mods, Where},
    plugin::Values,
    problem::Problem,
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
    /// The next digit goes on with the number.
    types: bool,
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
    /// The mouse is over this one.
    pub over: Option<usize>,
    /// The mechanism behind a field shows elsewhere, so its hint is only what it
    /// does.
    pub brief: bool,
    _changes: Vec<Subscription>,
}

fn texts(value: &Value) -> Vec<String> {
    let all = value.as_array().into_iter().flatten();
    all.filter_map(Value::as_str).map(str::to_string).collect()
}

/// A value as the text that an action gets.
fn word(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// How a value reads in the text field of this shape.
fn shown(shape: &Shape, value: &Value) -> String {
    match (shape, value) {
        // They stand above the text, which only finds more of them.
        (Shape::Picked, _) => String::new(),
        (Shape::Words, Value::Array(_)) => join_words(&texts(value)),
        (_, Value::Array(_)) => join_list(&texts(value)),
        _ => word(value),
    }
}

/// `by` steps on, but not past the ends.
fn step(at: usize, by: isize, count: usize) -> usize {
    at.saturating_add_signed(by).min(count.saturating_sub(1))
}

impl Field {
    pub fn text(&self, cx: &App) -> String {
        let input = self.input.as_ref();
        input.map_or_else(String::new, |input| input.read(cx).value().to_string())
    }

    /// `Null` when the default holds, so that the config stays short.
    pub fn now(&self, cx: &App) -> Value {
        let text = self.text(cx);
        let value = match (&self.plan.shape, text.trim()) {
            (Shape::Picked | Shape::Pressed, _) if self.value == json!([]) => Value::Null,
            (Shape::Picked, _) => self.value.clone(),
            _ if self.input.is_none() => self.value.clone(),
            (_, "") => Value::Null,
            (Shape::Words, text) => json!(split_words(text)),
            (Shape::List, text) => json!(split_list(text)),
            // A wrong number stays as it is, and the plugin says why.
            (Shape::Number, text) => serde_json::from_str(text).unwrap_or_else(|_| json!(text)),
            (_, text) => json!(text),
        };
        if value == self.plan.default {
            return Value::Null;
        }
        value
    }

    /// The value is the text, letter by letter.
    pub fn is_typed(&self) -> bool {
        self.input.is_some() && self.plan.shape != Shape::Picked
    }

    /// Put one more into a list, and no one twice.
    pub fn push(&mut self, one: String) {
        let mut all = self.value.as_array().cloned().unwrap_or_default();
        if !all.contains(&json!(one)) {
            all.push(json!(one));
        }
        self.value = Value::Array(all);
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

    pub fn control(&self) -> Option<gpui::Div> {
        self.input.as_ref().map(input)
    }

    /// The place of the value among those to choose from.
    fn place(&self) -> Option<usize> {
        let Shape::One(all) = &self.plan.shape else { return None };
        all.iter().position(|(value, _)| *value == self.value)
    }

    /// Left and right in a choice.
    pub(super) fn turn(&mut self, by: isize) {
        let place = self.place().unwrap_or(0);
        match &self.plan.shape {
            Shape::One(all) if !all.is_empty() => {
                self.value = all[step(place, by, all.len())].0.clone();
            }
            Shape::Many(all) => self.at = step(self.at, by, all.len()),
            Shape::Step { least, most, by: far } => {
                self.types = false;
                let now = self.number();
                let now = now.as_i64().or_else(|| now.as_f64().map(|now| now as i64));
                // Below the least one there is no value, where that means something.
                let none = self.plan.default.is_null();
                self.value = match now {
                    None if by < 0 => Value::Null,
                    None => json!(0.clamp(*least, *most)),
                    Some(now) if by < 0 && now <= *least && none => Value::Null,
                    Some(now) => {
                        json!(now.saturating_add(far * by as i64).clamp(*least, *most))
                    }
                };
            }
            _ => {}
        }
    }

    /// The value, or the one that holds without it.
    pub fn number(&self) -> &Value {
        if self.value.is_null() {
            &self.plan.default
        } else {
            &self.value
        }
    }

    /// The first digit starts a new number, and the next ones go on with it.
    pub(super) fn digit(&mut self, digit: Option<char>) {
        let goes_on = self.types || digit.is_none();
        let mut text = if goes_on { word(self.number()) } else { String::new() };
        match digit {
            Some(digit) => text.push(digit),
            None => _ = text.pop(),
        }
        self.types = true;
        match text.parse::<i64>() {
            Ok(number) => self.value = json!(number),
            Err(_) if text.is_empty() || text == "-" => {
                (self.value, self.types) = (Value::Null, false);
            }
            // Longer than any number.
            Err(_) => {}
        }
    }

    /// The next one, and round at the end.
    pub(super) fn next(&mut self) {
        let next = self.place().map_or(0, |at| at + 1);
        match &self.plan.shape {
            Shape::Many(_) => self.flip(self.at),
            Shape::One(all) if !all.is_empty() => {
                self.value = all[next % all.len()].0.clone();
            }
            _ => {}
        }
    }

    /// Take one of `Many` in or out. They keep the order of the schema.
    pub fn flip(&mut self, at: usize) {
        let Shape::Many(all) = &self.plan.shape else { return };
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
            over: None,
            brief: false,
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
        let empty = match shown(&plan.shape, &plan.default) {
            _ if plan.shape == Shape::Picked => "Type to find more".into(),
            text if text.is_empty() => plan.empty.clone(),
            text => format!("{text}, if you leave it empty").into(),
        };
        let types = !matches!(
            plan.shape,
            Shape::One(_)
                | Shape::Many(_)
                | Shape::Step { .. }
                | Shape::Keys
                | Shape::Pressed
                | Shape::Press
        );
        let input = match input {
            Some(input) => {
                input.update(cx, |input, cx| input.set_placeholder(empty, window, cx));
                Some(input)
            }
            None => types.then(|| {
                cx.new(|cx| {
                    let mut input = InputState::new(window, cx).placeholder(empty);
                    // Unlike a default value, this puts the cursor behind it.
                    input.set_value(shown(&plan.shape, &given), window, cx);
                    input
                })
            }),
        };
        if let Some(input) = &input {
            self._changes.push(cx.subscribe_in(input, window, |this, input, event, window, cx| {
                let did = match event {
                    InputEvent::Change => Did::Changed,
                    InputEvent::Focus => Did::Into(input.entity_id()),
                    _ => return,
                };
                this.did(did, window, cx);
            }));
        }
        // A choice that nobody made yet. A switch is off then, and any other one
        // without a "not set" is at its first value, which counts as edited.
        let open = match &plan.shape {
            Shape::One(all) if given.is_null() && plan.default.is_null() => Some(all),
            _ => None,
        };
        let is_first = open.is_some_and(|all| !is_switch(all));
        let value = match open {
            Some(all) if is_switch(all) => json!(false),
            Some(all) if all.iter().any(|(value, _)| value.is_null()) => Value::Null,
            Some(all) => all.first().map(|(value, _)| value.clone()).unwrap_or_default(),
            None if given.is_null() => plan.default.clone(),
            None => given,
        };
        let mut field = Field { plan, input, value, at: 0, types: false, before: Value::Null };
        if !is_first {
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
        match (&field.input, &field.plan.shape) {
            (Some(input), _) => {
                let text = text.to_string();
                input.update(cx, |input, cx| input.set_value(text, window, cx));
            }
            (None, Shape::One(all)) => {
                if let Some((value, _)) = all.iter().find(|(value, _)| word(value) == text) {
                    field.value = value.clone();
                }
            }
            _ => field.value = json!(text),
        }
    }

    /// Take a suggestion for the active field. One that ends with a space waits
    /// for more, so it stays in the text.
    pub fn accept(&mut self, value: &str, window: &mut Window, cx: &mut App) {
        let field = &mut self.all[self.active];
        let whole = field.plan.shape == Shape::Picked && !value.ends_with(' ');
        if whole {
            field.push(value.to_string());
        }
        self.set_text(self.active, if whole { "" } else { value }, window, cx);
    }

    /// The active field got longer, so bring all of it into sight.
    pub fn show_active(&self) {
        self.follow.set(true);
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
        let Some((other, wanted)) = &self.all[at].plan.only else { return true };
        self.find(other).is_some_and(|field| field.word(cx) == *wanted)
    }

    /// The values as texts, for an action.
    pub fn values(&self, cx: &App) -> Values {
        let fields = self.all.iter().filter(|field| !field.plan.is_own());
        fields.map(|field| (field.plan.key.clone(), field.word(cx))).collect()
    }

    /// Change what the user edited in an entry of the config, and nothing else.
    pub fn patch(&self, entry: &mut Map<String, Value>, cx: &App) {
        for at in 0..self.all.len() {
            self.patch_one(at, entry, cx);
        }
    }

    pub fn patch_one(&self, at: usize, entry: &mut Map<String, Value>, cx: &App) {
        let field = &self.all[at];
        let key = &field.plan.key;
        if field.plan.is_own() || matches!(field.plan.shape, Shape::Keys | Shape::Press) {
            return;
        }
        let edited = match &field.plan.only {
            // The user chose something else in its place.
            Some((other, _)) if !self.shows(at, cx) => {
                if self.find(other).is_some_and(|other| other.is_edited(cx)) {
                    entry.remove(key);
                }
                false
            }
            _ => field.is_edited(cx),
        };
        if !edited {
            return;
        }
        let switch = matches!(&field.plan.shape, Shape::One(all) if is_switch(all));
        match field.now(cx) {
            Value::Null => entry.remove(key),
            Value::Bool(false) if switch && field.plan.default.is_null() => entry.remove(key),
            value => entry.insert(key.clone(), value),
        };
    }

    /// Put each edit that `fits` into the entry, and say at the others what is
    /// wrong. Gives the places of those that changed something.
    pub fn take(
        &mut self,
        entry: &mut Map<String, Value>,
        fits: impl Fn(&Map<String, Value>) -> Result<(), Problem>,
        cx: &App,
    ) -> Vec<usize> {
        self.wrong.clear();
        let mut taken = Vec::new();
        for at in 0..self.all.len() {
            let mut with = entry.clone();
            self.patch_one(at, &mut with, cx);
            if with == *entry {
                continue;
            }
            let plan = &self.all[at].plan;
            let why = plan.refuses(&self.all[at].now(cx));
            match why.or_else(|| Some(fits(&with).err()?.to_string())) {
                Some(why) => self.wrong.push((plan.key.clone(), why)),
                None => {
                    *entry = with;
                    taken.push(at);
                }
            }
        }
        taken
    }

    /// What stands in each field now, also when it is no value of it.
    pub fn typed(&self, cx: &App) -> Vec<(String, Value)> {
        let typed = |field: &Field| match field.is_typed() {
            // What is found by typing is the value, and not what was typed.
            true => json!(field.text(cx)),
            false => field.value.clone(),
        };
        self.all.iter().map(|field| (field.plan.key.clone(), typed(field))).collect()
    }

    /// Put that back into the fields that there are.
    pub fn type_again(&mut self, typed: &[(String, Value)], window: &mut Window, cx: &mut App) {
        for (key, value) in typed {
            let Some(at) = self.all.iter().position(|field| field.plan.key == *key) else {
                continue;
            };
            match (self.all[at].is_typed(), value) {
                (true, Value::String(text)) => self.set_text(at, text, window, cx),
                (true, _) => {}
                (false, value) => self.all[at].value = value.clone(),
            }
        }
    }

    /// Nothing counts as an edit yet, also not a choice that nobody made.
    pub fn all_saved(&mut self, cx: &App) {
        (0..self.all.len()).for_each(|at| self.saved(at, cx));
    }

    /// It is saved, so only another value is an edit.
    pub fn saved(&mut self, at: usize, cx: &App) {
        let field = &mut self.all[at];
        field.before = field.now(cx);
    }

    pub fn wrong(&self, at: usize, cx: &App) -> Option<SharedString> {
        let field = &self.all[at];
        let told = self.wrong.iter().find(|(key, _)| *key == field.plan.key);
        let missing = || {
            let missing = self.tried && field.is_missing(cx);
            missing.then(|| format!("{} is missing", field.plan.label))
        };
        let refused = || field.plan.refuses(&field.now(cx));
        let wrong = told.map(|(_, text)| text.clone()).or_else(missing).or_else(refused);
        wrong.map(Into::into)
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
        let count = self.all.len();
        let on = |step: usize| {
            let by = by * step as isize;
            (self.active as isize + by).rem_euclid(count as isize) as usize
        };
        let next = (1..=count).map(on).find(|&at| self.shows(at, cx));
        self.go_to(next);
    }

    fn go_to(&mut self, at: Option<usize>) {
        if let Some(field) = self.all.get_mut(self.active) {
            field.types = false;
        }
        self.active = at.unwrap_or(self.active);
        self.asks = None;
        self.over = None;
        self.follow.set(true);
    }

    pub(super) fn edge(&mut self, by: isize, cx: &App) {
        let mut all = (0..self.all.len()).filter(|&at| self.shows(at, cx));
        let at = if by < 0 { all.next() } else { all.next_back() };
        self.go_to(at);
    }

    pub(super) fn page(&mut self, by: isize) {
        let (most, page) = (self.scroll.max_offset().y, self.scroll.bounds().size.height * 0.85);
        let mut offset = self.scroll.offset();
        offset.y = (offset.y - page * by as f32).clamp(-most, px(0.));
        self.scroll.set_offset(offset);
    }

    /// What the field with the keyboard is for, and how it works.
    pub fn how(&self) -> Option<SharedString> {
        let field = self.all.get(self.over.unwrap_or(self.active))?;
        Some(plain(&field.plan.hint).1).filter(|how| !how.is_empty()).map(Into::into)
    }

    /// The keys that change the value.
    pub fn hints(&self) -> Vec<(Command, &'static str)> {
        let turn = |more| vec![(Command::Less, ""), (Command::More, more)];
        match self.field().map(|field| &field.plan.shape) {
            Some(Shape::One(all)) if is_switch(all) => vec![(Command::Press, "Switch")],
            Some(Shape::One(_) | Shape::Step { .. }) => turn("Change"),
            Some(Shape::Many(_)) => {
                [turn("Another one"), vec![(Command::Press, "Switch")]].concat()
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn go_into(&mut self, input: EntityId) -> bool {
        let is = |field: &Field| field.input.as_ref().map(Entity::entity_id) == Some(input);
        let at = self.all.iter().position(is).filter(|at| *at != self.active);
        if let Some(at) = at {
            self.active = at;
            self.asks = None;
        }
        at.is_some()
    }

    /// What Enter does now when it does not send the form.
    pub fn enters(&self) -> Option<&'static str> {
        match self.field().map(|field| &field.plan.shape) {
            _ if self.suggestions.picked.is_some() => Some("Take it"),
            Some(Shape::Keys | Shape::Pressed) => Some("Record a key"),
            Some(Shape::Press) if self.field().is_some_and(|one| one.plan.key == "#try") => {
                Some("Try it")
            }
            Some(Shape::Press) => Some("Show it"),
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
    pub fn key(&mut self, command: Option<Command>, chord: &Chord, cx: &App) -> Did {
        let at = self.active;
        let picked = self.suggestions.picked;
        let Some(field) = self.all.get(at) else {
            return if command == Some(Command::Confirm) { Did::Submit } else { Did::Nothing };
        };
        let shape = &field.plan.shape;
        let does = matches!(shape, Shape::Keys | Shape::Pressed | Shape::Press);
        let finds = *shape == Shape::Picked && !field.text(cx).is_empty();
        match command {
            Some(Command::Confirm | Command::Accept) if picked.is_some() => {
                return Did::Accept(picked.unwrap_or(0));
            }
            Some(Command::Confirm) if does => return Did::Press(at),
            // The answer to what was typed is on its way, or there is none.
            Some(Command::Confirm) if finds => return Did::Nothing,
            Some(Command::Confirm) => return Did::Submit,
            Some(Command::Accept) => return Did::Go(1),
            Some(Command::PreviousPane) => return Did::Go(-1),
            Some(Command::PageUp) => return Did::Page(-1),
            Some(Command::PageDown) => return Did::Page(1),
            _ => {}
        }
        let alone = chord.mods == Mods::default();
        let key = if alone { chord.key.as_str() } else { "" };
        let by = if key == "down" || command == Some(Command::More) { 1 } else { -1 };
        let steps = matches!(shape, Shape::Step { .. });
        match command {
            Some(Command::Less | Command::More) if picked.is_some() && *shape == Shape::Icon => {
                // The signs stand side by side.
                self.suggestions.step(by);
                return Did::Nothing;
            }
            // Alone, it goes to the start of the text.
            Some(Command::First | Command::Last) if !(alone && field.input.is_some()) => {
                return Did::Edge(if command == Some(Command::First) { -1 } else { 1 });
            }
            // Without a text, it takes the last one out of the list.
            _ if key == "backspace" && *shape == Shape::Picked && !finds => {}
            _ if field.input.is_some() && !matches!(key, "down" | "up") => return Did::Text,
            Some(Command::Less | Command::More) => return Did::Turn(at, by),
            Some(Command::Press) if does => return Did::Press(at),
            Some(Command::Press) => return Did::Next(at),
            _ => {}
        }
        match key {
            "down" | "up" if self.suggestions.step(by) => Did::Nothing,
            "down" | "up" => Did::Go(by),
            "backspace" if steps => Did::Digit(at, None),
            "-" if steps => Did::Digit(at, Some('-')),
            _ if steps && key.len() == 1 && key.as_bytes()[0].is_ascii_digit() => {
                Did::Digit(at, key.chars().next())
            }
            "backspace" if matches!(shape, Shape::Keys | Shape::Pressed | Shape::Picked) => {
                let last = field.value.as_array().and_then(|all| all.len().checked_sub(1));
                last.map_or(Did::Nothing, |last| Did::Drop(at, last))
            }
            // The keys of the app sleep while a form is open.
            _ => Did::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: docs/specs/forms.md#8
    #[test]
    fn the_arrows_stay_within_the_limits_and_many_keep_their_order() {
        let field = |shape, value| Field {
            plan: Plan::new("wide", "Wide", shape),
            input: None,
            value,
            at: 0,
            types: false,
            before: Value::Null,
        };
        let mut wide = field(Shape::Step { least: 0, most: 25, by: 10 }, json!(12));
        for (by, want) in [
            (1, json!(22)),
            (1, json!(25)),
            (-3, json!(0)),
            (-1, Value::Null),
            (-1, Value::Null),
            (1, json!(0)),
        ] {
            wide.turn(by);
            assert_eq!(wide.value, want);
        }
        wide.plan.default = json!(15);
        wide.turn(-1);
        assert_eq!(wide.value, json!(0), "it always has a value");
        let all = ["a", "b", "c"].map(|name| (json!(name), name.into())).to_vec();
        let mut show = field(Shape::Many(all), json!(["c"]));
        show.flip(0);
        show.turn(1);
        assert_eq!((show.value, show.at), (json!(["a", "c"]), 1));
    }
}
