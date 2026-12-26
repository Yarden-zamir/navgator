//! One unified create sheet instead of a menu followed by a form.
//!
//! A smart top field understands what is typed or pasted; a row of creator
//! kinds sits right below it (best guess first for the selected item); only
//! the remaining fields of the active kind appear below; and the resulting
//! path updates live. Switching kinds with Tab changes nothing the user typed.

pub mod action_menu;
mod draw;
pub mod input;

use super::{FormField, News, Overlay, Shell};
use gpui::{prelude::*, Context, Entity, Subscription, Window};
use gpui_component::input::{InputEvent, InputState};
use input::{classify, pick_creator, primary_field_index, Detected};
use navgator_core::{
    command::{Chord, Command, Mods},
    item::Item,
    plugin::{Action, Cancel, Event, FieldKind, Outlook, Suggestion, Values},
    problem::Problem,
};
use std::{collections::BTreeMap, sync::Arc};

/// Where keyboard focus currently sits inside the create sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CreateFocus {
    /// The top smart input field.
    Smart,
    /// A secondary field (index into `CreateSheet::secondary`).
    Field(usize),
}

pub struct CreateSheet {
    pub near: Option<Arc<Item>>,
    pub creators: Vec<Action>,
    pub active: usize,
    /// True once the user explicitly chose a kind (Tab, click, or recipe id).
    pub pinned: bool,
    pub smart: Entity<InputState>,
    typed: String,
    pub detected: Detected,
    /// Index of the primary field in `creators[active].fields` (if any).
    pub primary: Option<usize>,
    /// Non-primary fields of the active creator, paired with their original
    /// index in `creators[active].fields`.
    pub secondary: Vec<(usize, FormField)>,
    /// Remembers edits to secondary fields across kind switches.
    remembered: BTreeMap<(usize, String), String>,
    pub focus: CreateFocus,
    pub outlook: Outlook,
    pub tried: bool,
    pub problem: Option<Problem>,
    pub suggestions: Vec<Suggestion>,
    pub picked: Option<usize>,
    pub running: Option<u64>,
    suggesting: Cancel,
    turn: u64,
    _smart_sub: Subscription,
    _field_subs: Vec<Subscription>,
}

impl CreateSheet {
    pub fn active_creator(&self) -> Option<&Action> {
        self.creators.get(self.active)
    }

    pub fn input(&self) -> Option<Entity<InputState>> {
        match self.focus {
            CreateFocus::Smart => Some(self.smart.clone()),
            CreateFocus::Field(at) => self.secondary.get(at)?.1.input.clone(),
        }
    }

    /// All values for the currently active creator.
    pub fn values(&self, cx: &gpui::App) -> Values {
        let mut values = Values::new();
        let Some(creator) = self.active_creator() else {
            return values;
        };
        let typed = self.smart.read(cx).value().to_string();
        if let Some(primary) = self.primary {
            if let Some(field) = creator.fields.get(primary) {
                values.insert(field.id.clone(), typed);
            }
        }
        for (_, field) in &self.secondary {
            values.insert(field.field.id.clone(), field.text(cx));
        }
        values
    }

    /// Whether secondary field `at` (index into `self.secondary`) should show.
    pub fn shows_secondary(&self, at: usize, cx: &gpui::App) -> bool {
        let Some((_, field)) = self.secondary.get(at) else {
            return false;
        };
        let Some((other, wanted)) = &field.field.only else {
            return true;
        };
        let values = self.values(cx);
        values.get(other).is_some_and(|value| value == wanted)
    }

    /// Validation error for a field by its id.
    pub fn wrong_id(&self, id: &str, cx: &gpui::App) -> Option<gpui::SharedString> {
        if let Some((_, text)) = self.outlook.wrong.iter().find(|(have, _)| have == id) {
            return Some(text.clone().into());
        }
        let creator = self.active_creator()?;
        let field = creator.fields.iter().find(|field| field.id == id)?;
        let values = self.values(cx);
        let value = values.get(id).map_or("", String::as_str);
        let missing = self.tried && field.required && value.trim().is_empty();
        missing.then(|| format!("{} is missing", field.label).into())
    }

    pub fn primary_wrong(&self, cx: &gpui::App) -> Option<gpui::SharedString> {
        let creator = self.active_creator()?;
        let primary = self.primary?;
        self.wrong_id(&creator.fields[primary].id, cx)
    }

    /// The field id and kind that currently receive suggestions.
    pub fn focused_field(&self) -> Option<(&str, &FieldKind)> {
        let creator = self.active_creator()?;
        match self.focus {
            CreateFocus::Smart => {
                let field = creator.fields.get(self.primary?)?;
                Some((&field.id, &field.kind))
            }
            CreateFocus::Field(at) => {
                let field = &self.secondary.get(at)?.1.field;
                Some((&field.id, &field.kind))
            }
        }
    }

    pub fn check(&mut self, cx: &gpui::App) -> bool {
        self.tried = true;
        if self.primary_wrong(cx).is_some() {
            self.focus = CreateFocus::Smart;
            return false;
        }
        for at in 0..self.secondary.len() {
            if self.shows_secondary(at, cx) {
                let id = self.secondary[at].1.field.id.clone();
                if self.wrong_id(&id, cx).is_some() {
                    self.focus = CreateFocus::Field(at);
                    return false;
                }
            }
        }
        true
    }

    pub(crate) fn suggested(&mut self, turn: u64, suggestions: Vec<Suggestion>) {
        if turn == self.turn {
            self.suggestions = suggestions;
            self.suggestions.truncate(50);
            self.picked = None;
        }
    }

    fn save_secondary(&mut self, cx: &gpui::App) {
        let active = self.active;
        for (_, field) in &self.secondary {
            self.remembered
                .insert((active, field.field.id.clone()), field.text(cx));
        }
    }

    fn visible_secondary(&self, cx: &gpui::App) -> Vec<usize> {
        (0..self.secondary.len())
            .filter(|&at| self.shows_secondary(at, cx))
            .collect()
    }
}

impl Shell {
    /// Open the unified create sheet (or pre-select a specific creator id).
    pub(super) fn show_create_sheet(
        &mut self,
        recipe: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let near = self.list.read(cx).item().map(|item| Arc::new(item.clone()));
        let creators = self.host.creators(near.as_deref());
        if creators.is_empty() {
            return self.say("There is nothing to create here", window, cx);
        }
        let (active, pinned) = match recipe {
            Some(id) => match creators.iter().position(|action| action.id == id) {
                Some(at) => (at, true),
                None => {
                    let problem = Problem::new(format!("There is no way to create {id:?} here"));
                    return self.trouble(problem, window, cx);
                }
            },
            None => (0, false),
        };
        let initial_primary = primary_field_index(&creators[active], &classify(""));
        let initial_value = initial_primary
            .and_then(|at| creators[active].fields.get(at))
            .map(|field| field.value.clone())
            .unwrap_or_default();
        let placeholder = smart_placeholder(&creators[active], initial_primary);
        let smart = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(placeholder);
            if !initial_value.is_empty() {
                input.set_value(initial_value.clone(), window, cx);
            }
            input
        });
        let smart_sub = cx.subscribe_in(&smart, window, |this, _, event, window, cx| match event {
            InputEvent::Change => this.create_smart_changed(window, cx),
            InputEvent::Focus => this.create_focus_smart(window, cx),
            _ => {}
        });
        let detected = classify(&initial_value);
        let sheet = CreateSheet {
            near,
            creators,
            active,
            pinned,
            smart,
            typed: initial_value,
            detected,
            primary: initial_primary,
            secondary: Vec::new(),
            remembered: BTreeMap::new(),
            focus: CreateFocus::Smart,
            outlook: Outlook::default(),
            tried: false,
            problem: None,
            suggestions: Vec::new(),
            picked: None,
            running: None,
            suggesting: Cancel::default(),
            turn: 0,
            _smart_sub: smart_sub,
            _field_subs: Vec::new(),
        };
        self.show_overlay(Overlay::Create(Box::new(sheet)), window, cx);
        self.rebuild_create_fields(window, cx);
        self.create_refresh(window, cx);
    }

    fn rebuild_create_fields(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Create(sheet)) = &mut self.overlay else {
            return;
        };
        let active = sheet.active;
        let Some(creator) = sheet.creators.get(active).cloned() else {
            return;
        };
        let primary = primary_field_index(&creator, &sheet.detected);
        sheet.primary = primary;
        let placeholder = smart_placeholder(&creator, primary);
        let smart = sheet.smart.clone();
        let remembered = sheet.remembered.clone();
        let mut secondary = Vec::new();
        let mut subs = Vec::new();
        for (index, field) in creator.fields.into_iter().enumerate() {
            if Some(index) == primary {
                continue;
            }
            let saved = remembered.get(&(active, field.id.clone())).cloned();
            let value = saved.unwrap_or_else(|| match &field.kind {
                FieldKind::Choice(all) if field.value.is_empty() => {
                    all.first().map(|one| one.value.clone()).unwrap_or_default()
                }
                FieldKind::Switch if field.value.is_empty() => "false".to_string(),
                _ => field.value.clone(),
            });
            let typed = !matches!(field.kind, FieldKind::Choice(_) | FieldKind::Switch);
            let input = typed.then(|| {
                let input = cx.new(|cx| {
                    let mut input = InputState::new(window, cx).placeholder(field.hint.clone());
                    input.set_value(value.clone(), window, cx);
                    input
                });
                subs.push(
                    cx.subscribe_in(
                        &input,
                        window,
                        |this, input, event, window, cx| match event {
                            InputEvent::Change => this.create_refresh(window, cx),
                            InputEvent::Focus => this.create_focus_field(input, window, cx),
                            _ => {}
                        },
                    ),
                );
                input
            });
            secondary.push((index, FormField::new(field, input, value)));
        }
        if let Some(Overlay::Create(sheet)) = &mut self.overlay {
            sheet.secondary = secondary;
            sheet._field_subs = subs;
            sheet.suggestions.clear();
            sheet.picked = None;
            sheet.problem = None;
            sheet.tried = false;
            if let CreateFocus::Field(at) = sheet.focus {
                if at >= sheet.secondary.len() {
                    sheet.focus = CreateFocus::Smart;
                }
            }
        }
        smart.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx)
        });
    }

    /// Switch the active creator kind. Preserves whatever the user typed in
    /// the smart input field.
    pub(crate) fn select_create_kind(
        &mut self,
        at: usize,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = match &mut self.overlay {
            Some(Overlay::Create(sheet)) if at < sheet.creators.len() => {
                if pinned {
                    sheet.pinned = true;
                }
                if sheet.active == at {
                    false
                } else {
                    sheet.save_secondary(cx);
                    sheet.active = at;
                    sheet.focus = CreateFocus::Smart;
                    true
                }
            }
            _ => return,
        };
        if changed {
            self.rebuild_create_fields(window, cx);
            self.create_refresh(window, cx);
            self.apply_focus(window, cx);
        }
        cx.notify();
    }

    fn create_smart_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let switch_to = match &mut self.overlay {
            Some(Overlay::Create(sheet)) => {
                let typed = sheet.smart.read(cx).value().to_string();
                if typed == sheet.typed {
                    return;
                }
                sheet.typed = typed.clone();
                sheet.detected = classify(&typed);
                if !sheet.pinned {
                    let best = pick_creator(&sheet.creators, &sheet.detected);
                    (best != sheet.active).then_some(best)
                } else {
                    None
                }
            }
            _ => return,
        };
        if let Some(best) = switch_to {
            self.select_create_kind(best, false, window, cx);
        } else {
            self.create_refresh(window, cx);
        }
    }

    fn create_focus_smart(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::Create(sheet)) = &mut self.overlay {
            if sheet.focus != CreateFocus::Smart {
                sheet.focus = CreateFocus::Smart;
                sheet.suggestions.clear();
                sheet.picked = None;
                self.create_refresh(window, cx);
            }
        }
    }

    fn create_focus_field(
        &mut self,
        input: &Entity<InputState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = match &self.overlay {
            Some(Overlay::Create(sheet)) => sheet
                .secondary
                .iter()
                .position(|(_, field)| field.input.as_ref() == Some(input)),
            _ => None,
        };
        if let Some(at) = at {
            if let Some(Overlay::Create(sheet)) = &mut self.overlay {
                if sheet.focus != CreateFocus::Field(at) {
                    sheet.focus = CreateFocus::Field(at);
                    sheet.suggestions.clear();
                    sheet.picked = None;
                    self.create_refresh(window, cx);
                }
            }
        }
    }

    /// Recompute live outlook and suggestions for the active creator & field.
    pub(crate) fn create_refresh(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.counter += 1;
        let turn = self.counter;
        let Some(Overlay::Create(sheet)) = &mut self.overlay else {
            return;
        };
        let Some(creator) = sheet.active_creator().cloned() else {
            return;
        };
        let values = sheet.values(cx);
        let near = sheet.near.as_deref();
        sheet.outlook = self.host.outlook(near, &creator, &values);
        sheet.suggesting.cancel();
        sheet.turn = turn;
        sheet.picked = None;
        let suggestable = sheet.focused_field().and_then(|(id, kind)| {
            matches!(kind, FieldKind::Pick | FieldKind::Folder).then(|| id.to_string())
        });
        if let Some(field_id) = suggestable {
            let send = self.news.clone();
            sheet.suggesting =
                self.host
                    .suggest(near, &creator, &field_id, &values, move |event| {
                        if let Event::Item(suggestions) = event {
                            let _ = send.send(News::Suggested(turn, suggestions));
                        }
                    });
        } else {
            sheet.suggestions.clear();
        }
        cx.notify();
    }

    pub(crate) fn create_accept(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Create(sheet)) = &mut self.overlay else {
            return;
        };
        let Some(value) = sheet.suggestions.get(at).map(|one| one.value.clone()) else {
            return;
        };
        match sheet.focus {
            CreateFocus::Smart => {
                sheet.typed = value.clone();
                sheet.smart.update(cx, |input, cx| {
                    input.set_value(value, window, cx);
                });
            }
            CreateFocus::Field(index) => {
                if let Some((_, field)) = sheet.secondary.get_mut(index) {
                    field.set(&value, window, cx);
                }
            }
        }
        self.create_refresh(window, cx);
        self.apply_focus(window, cx);
    }

    pub(crate) fn create_turn_field(
        &mut self,
        at: usize,
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Overlay::Create(sheet)) = &mut self.overlay {
            if let Some((_, field)) = sheet.secondary.get_mut(at) {
                sheet.focus = CreateFocus::Field(at);
                field.turn(by);
            }
        }
        self.create_refresh(window, cx);
        self.apply_focus(window, cx);
    }

    pub(crate) fn create_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Create(sheet)) = &mut self.overlay else {
            return;
        };
        if sheet.running.is_some() || !sheet.check(cx) {
            self.apply_focus(window, cx);
            return cx.notify();
        }
        let Some(creator) = sheet.active_creator().cloned() else {
            return;
        };
        let values = sheet.values(cx);
        let near = sheet.near.clone();
        let before = self.counter;
        self.start_now(creator, near, values, window, cx);
        if let Some(Overlay::Create(sheet)) = &mut self.overlay {
            sheet.running = Some(before + 1);
            sheet.problem = None;
        }
        cx.notify();
    }

    /// `false` lets the focused text input handle the keystroke.
    pub(super) fn create_key(
        &mut self,
        command: Option<Command>,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(Overlay::Create(sheet)) = &mut self.overlay else {
            return false;
        };
        let plain = chord.mods == Mods::default();
        let typed = sheet.input().is_some();
        let focus = sheet.focus;
        let picked = sheet.picked;
        let count = sheet.suggestions.len();
        let kinds = sheet.creators.len();
        let active = sheet.active;
        let visible = sheet.visible_secondary(cx);

        match (command, chord.key.as_str()) {
            (Some(Command::Confirm), _) => match picked {
                Some(at) => self.create_accept(at, window, cx),
                None => self.create_submit(window, cx),
            },
            // Tab accepts a highlighted suggestion; otherwise on Smart it cycles
            // creator kinds without changing what the user typed, and on a
            // secondary field it walks to the next field.
            (Some(Command::Accept), _) if picked.is_some() => {
                self.create_accept(picked.unwrap_or(0), window, cx);
            }
            (Some(Command::Accept), _) => match focus {
                CreateFocus::Smart if kinds > 1 => {
                    let next = (active + 1) % kinds;
                    self.select_create_kind(next, true, window, cx);
                }
                _ => {
                    self.create_walk(1, &visible, window, cx);
                }
            },
            (Some(Command::PreviousPane), _) => match focus {
                CreateFocus::Smart if kinds > 1 => {
                    let prev = (active + kinds - 1) % kinds;
                    self.select_create_kind(prev, true, window, cx);
                }
                _ => {
                    self.create_walk(-1, &visible, window, cx);
                }
            },
            // Down walks suggestions first; when none, moves to secondary fields.
            (_, "down") if plain && count > 0 => {
                if let Some(Overlay::Create(sheet)) = &mut self.overlay {
                    sheet.picked = Some(sheet.picked.map_or(0, |at| (at + 1) % count));
                }
            }
            (_, "up") if plain && picked.is_some() => {
                if let Some(Overlay::Create(sheet)) = &mut self.overlay {
                    sheet.picked = sheet.picked.and_then(|at| at.checked_sub(1));
                }
            }
            (_, "down") if plain => {
                self.create_walk(1, &visible, window, cx);
            }
            (_, "up") if plain => {
                self.create_walk(-1, &visible, window, cx);
            }
            (_, "left") if !typed => {
                if let CreateFocus::Field(at) = focus {
                    self.create_turn_field(at, -1, window, cx);
                }
            }
            (_, "right" | "space") if !typed => {
                if let CreateFocus::Field(at) = focus {
                    self.create_turn_field(at, 1, window, cx);
                }
            }
            _ => return !typed,
        }
        cx.notify();
        true
    }

    fn create_walk(
        &mut self,
        by: isize,
        visible: &[usize],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Overlay::Create(sheet)) = &mut self.overlay else {
            return;
        };
        let mut stops = Vec::with_capacity(visible.len() + 1);
        stops.push(CreateFocus::Smart);
        for &at in visible {
            stops.push(CreateFocus::Field(at));
        }
        let now = stops
            .iter()
            .position(|stop| *stop == sheet.focus)
            .unwrap_or(0);
        let next = (now as isize + by).rem_euclid(stops.len() as isize) as usize;
        sheet.focus = stops[next];
        sheet.suggestions.clear();
        sheet.picked = None;
        self.create_refresh(window, cx);
        self.apply_focus(window, cx);
    }
}

fn smart_placeholder(creator: &Action, primary: Option<usize>) -> String {
    if let Some(field) = primary.and_then(|at| creator.fields.get(at)) {
        if !field.hint.is_empty() {
            return field.hint.clone();
        }
        if !field.label.is_empty() {
            return format!("{} — or paste a repo, URL, #12, branch", field.label);
        }
    }
    "Type a name, owner/name, URL, #12, or branch".to_string()
}
