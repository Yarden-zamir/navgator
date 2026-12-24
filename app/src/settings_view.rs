//! The settings screen: a form that the config JSON schema drives, and the
//! TOML text of the file. `navgator::settings` writes the file and keeps its
//! comments.

use crate::{
    keys,
    navigator::Navigator,
    schema::{self, Seg},
    theme::{jaw, Jaw, Palette, Quiet, MONO},
    view::{button, icon, picker_row, plain_input, tip, HEADER, TEETH},
};
use gpui::{
    div, prelude::*, px, relative, rems, AnyElement, Context, CursorStyle, Entity, FontWeight,
    Keystroke, ScrollHandle, SharedString, Subscription, WeakEntity, Window,
};
use gpui_component::input::{Editor, EditorState, InputEvent, InputState, Textarea, TextareaState};
use navgator::{
    create::path_suggestions_for_input,
    engine::Engine,
    settings::{rebase, update, SettingsUpdate, SettingsView as View},
};
use serde_json::Value;
use std::{collections::HashMap, sync::Arc};

/// The sections in reading order. A section that the schema adds later comes
/// last.
const SECTION_ORDER: [&str; 11] = [
    "paths",
    "actions",
    "create",
    "keybindings",
    "sort",
    "preview",
    "remote",
    "branches",
    "ui",
    "app",
    "web",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Form,
    Toml,
}

/// What an input edits, which decides how its text becomes a value and what
/// completes it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Text,
    Path,
    ActionId,
    BindingTarget,
    Number,
    /// The key of a new table entry; not a value of the file yet.
    NewKey,
}

enum Field {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
}

struct Bound {
    path: Vec<Seg>,
    field: Field,
    _subscription: Subscription,
}

struct Status {
    text: String,
    error: bool,
}

pub struct SettingsView {
    engine: Arc<Engine>,
    navigator: WeakEntity<Navigator>,
    view: View,
    draft: Value,
    tab: Tab,
    filter: Entity<InputState>,
    toml: Entity<EditorState>,
    inputs: HashMap<String, Bound>,
    /// Sections that the user opened or closed.
    open: HashMap<String, bool>,
    new_keys: HashMap<String, String>,
    /// The table whose new key the next key press fills.
    recording: Option<String>,
    /// The input that has the keyboard, and its completions.
    completing: Option<(String, Vec<String>)>,
    /// The completion that Enter takes, once an arrow key chose one.
    choice: Option<usize>,
    choice_scroll: ScrollHandle,
    /// Counts the path lookups; only the last one may answer.
    lookup: u64,
    /// Counts how often a completion list opened.
    shown: u64,
    status: Option<Status>,
    saving: bool,
    /// Esc was pressed once while changes were not saved.
    warned: bool,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// What the text of a string setting means, from where it sits in the file.
fn string_kind(path: &[Seg]) -> Kind {
    let key = |index: usize| match path.get(index) {
        Some(Seg::Key(key)) => key.as_str(),
        _ => "",
    };
    match (key(0), key(1), path.len()) {
        ("paths", _, 3) | ("sort", "ignore", 4) => Kind::Path,
        ("actions", "picker", 3) => Kind::ActionId,
        ("keybindings", _, 3) => Kind::BindingTarget,
        _ if key(path.len().saturating_sub(1)) == "current_dir" => Kind::Path,
        _ => Kind::Text,
    }
}

fn is_multiline(path: &[Seg]) -> bool {
    matches!(path.last(), Some(Seg::Key(key)) if key == "shell")
}

/// The name of a list item: its label, name or id.
fn item_title(item: &Value, index: usize) -> String {
    let name = ["label", "name", "id"]
        .iter()
        .find_map(|key| item.get(key).and_then(Value::as_str))
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("Item {}", index + 1), str::to_string);
    match item.get("type").and_then(Value::as_str) {
        Some(kind) => format!("{name} · {kind}"),
        None => name,
    }
}

impl SettingsView {
    pub fn new(
        engine: Arc<Engine>,
        navigator: WeakEntity<Navigator>,
        view: View,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Search settings"));
        let toml = cx.new(|cx| {
            EditorState::new(window, cx)
                .language("toml")
                .default_value(view.text.clone())
        });
        let subscriptions = vec![
            cx.subscribe(&filter, |_, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
            cx.subscribe(&toml, |this: &mut Self, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    // A new edit needs a new warning, and "Saved" is over.
                    if this.tab == Tab::Toml && this.is_dirty(cx) {
                        this.warned = false;
                        this.status = None;
                    }
                    cx.notify();
                }
            }),
        ];
        filter.update(cx, |filter, cx| filter.focus(window, cx));
        Self {
            engine,
            navigator,
            draft: view.values.clone(),
            view,
            tab: Tab::Form,
            filter,
            toml,
            inputs: HashMap::new(),
            open: HashMap::new(),
            new_keys: HashMap::new(),
            recording: None,
            completing: None,
            choice: None,
            choice_scroll: ScrollHandle::new(),
            lookup: 0,
            shown: 0,
            status: None,
            saving: false,
            warned: false,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    // -------------------------------------------------------------- state

    pub fn is_dirty(&self, cx: &gpui::App) -> bool {
        match self.tab {
            Tab::Form => self.draft != self.view.values,
            Tab::Toml => self.toml.read(cx).value() != self.view.text.as_str(),
        }
    }

    pub fn status_text(&self) -> Option<(&str, bool)> {
        self.status
            .as_ref()
            .map(|status| (status.text.as_str(), status.error))
    }

    pub fn set_filter(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.filter.update(cx, |filter, cx| {
            filter.set_value(text.to_string(), window, cx)
        });
        cx.notify();
    }

    fn set(&mut self, path: &[Seg], value: Option<Value>, cx: &mut Context<Self>) {
        schema::set(&mut self.draft, path, value);
        // "Saved" is no longer true.
        self.status = None;
        self.warned = false;
        cx.notify();
    }

    /// Change the shape of the draft. Inputs find their value by path, so
    /// all of them start again from the draft.
    pub fn restructure(&mut self, path: &[Seg], value: Option<Value>, cx: &mut Context<Self>) {
        self.inputs.clear();
        self.completing = None;
        self.set(path, value, cx);
    }

    fn show(&mut self, view: View, window: &mut Window, cx: &mut Context<Self>) {
        // Replacing the same text would lose the cursor, the scroll position
        // and the undo history.
        if self.toml.read(cx).value() != view.text.as_str() {
            let text = view.text.clone();
            self.toml
                .update(cx, |toml, cx| toml.set_value(text, window, cx));
        }
        if self.draft != view.values {
            self.draft = view.values.clone();
            self.inputs.clear();
            self.new_keys.clear();
        }
        self.view = view;
        self.completing = None;
        self.recording = None;
        self.warned = false;
        cx.notify();
    }

    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving || !self.is_dirty(cx) {
            return;
        }
        self.saving = true;
        let change = match self.tab {
            Tab::Form => SettingsUpdate::Values {
                values: self.draft.clone(),
                base: Some(self.view.values.clone()),
            },
            Tab::Toml => SettingsUpdate::Text {
                text: self.toml.read(cx).value().to_string(),
                base: Some(self.view.text.clone()),
            },
        };
        let (saved_draft, saved_text) =
            (self.draft.clone(), self.toml.read(cx).value().to_string());
        let engine = Arc::clone(&self.engine);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { update(&engine, change) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.saving = false;
                this.status = Some(match result {
                    Ok(view) => {
                        let edited = this.draft != saved_draft
                            || this.toml.read(cx).value() != saved_text.as_str();
                        let text = if edited {
                            // Typing went on during the save. Those edits
                            // stay and wait for the next save.
                            this.keep_edits(view, &saved_draft, window, cx)
                        } else {
                            this.show(view, window, cx);
                            "Saved. navgator loaded the new config."
                        };
                        Status {
                            text: text.to_string(),
                            error: false,
                        }
                    }
                    Err(error) => Status {
                        text: error,
                        error: true,
                    },
                });
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Take the saved file as the new baseline under edits that are newer.
    fn keep_edits(
        &mut self,
        view: View,
        saved_draft: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &'static str {
        // The saved file can hold edits of other programs, so move the newer
        // edits onto it. On a clash the user's own edit stays in the form.
        if let Ok(draft) = rebase(saved_draft, &view.values, &self.draft, "") {
            let old = std::mem::replace(&mut self.draft, draft);
            let draft = &self.draft;
            // Inputs hold their own text; drop those whose value changed.
            self.inputs.retain(|_, bound| {
                schema::get(&old, &bound.path) == schema::get(draft, &bound.path)
            });
        }
        // The other view shows the saved file.
        match self.tab {
            Tab::Form => {
                let text = view.text.clone();
                self.toml
                    .update(cx, |toml, cx| toml.set_value(text, window, cx));
            }
            Tab::Toml => {
                self.draft = view.values.clone();
                self.inputs.clear();
            }
        }
        self.view = view;
        self.warned = false;
        cx.notify();
        "Saved. The changes you made since then are not saved yet."
    }

    fn discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.draft = self.view.values.clone();
        let text = self.view.text.clone();
        self.toml
            .update(cx, |toml, cx| toml.set_value(text, window, cx));
        self.inputs.clear();
        self.new_keys.clear();
        self.status = None;
        self.warned = false;
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_dirty(cx) && !self.warned {
            self.warned = true;
            self.status = Some(Status {
                text: "Changes are not saved. ⌘S saves them, Esc again drops them.".to_string(),
                error: true,
            });
            cx.notify();
            return;
        }
        // The navigator may be in an update that called us, so close later.
        let navigator = self.navigator.clone();
        window.defer(cx, move |window, cx| {
            navigator
                .update(cx, |navigator, cx| navigator.close_settings(window, cx))
                .ok();
        });
    }

    pub fn show_toml(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.switch_tab(Tab::Toml, window, cx);
    }

    fn switch_tab(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab == tab || self.saving {
            return;
        }
        if self.is_dirty(cx) {
            self.status = Some(Status {
                text: "Save or discard the changes before you switch views.".to_string(),
                error: true,
            });
        } else {
            self.tab = tab;
            self.completing = None;
            match tab {
                Tab::Form => self
                    .filter
                    .update(cx, |filter, cx| filter.focus(window, cx)),
                Tab::Toml => self.toml.update(cx, |toml, cx| toml.focus(window, cx)),
            }
        }
        cx.notify();
    }

    pub fn on_key(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(table) = self.recording.take() {
            if let Some(chord) = keys::chord(keystroke) {
                self.set_new_key(&table, chord.as_str(), cx);
            }
            return true;
        }
        match (keystroke.key.as_str(), keystroke.modifiers.platform) {
            ("s", true) => self.save(window, cx),
            ("f", true) if self.tab == Tab::Form => self
                .filter
                .update(cx, |filter, cx| filter.focus(window, cx)),
            ("w", true) => self.close(window, cx),
            ("escape", _) if self.choices() > 0 => {
                self.completing = None;
                cx.notify();
            }
            ("up" | "down", false) if self.choices() > 0 => {
                let count = self.choices();
                let next = match (self.choice, keystroke.key == "up") {
                    (None, false) => 0,
                    (None, true) => count - 1,
                    (Some(at), false) => (at + 1) % count,
                    (Some(at), true) => (at + count - 1) % count,
                };
                self.choice = Some(next);
                self.choice_scroll.scroll_to_item(next);
                cx.notify();
            }
            ("enter", false) if self.choice.is_some() && self.choices() > 0 => {
                if let (Some((id, values)), Some(at)) = (self.completing.take(), self.choice) {
                    self.choose(&id, values[at.min(values.len() - 1)].clone(), window, cx);
                }
            }
            ("escape", _) => self.close(window, cx),
            ("tab", _) if self.tab == Tab::Form => {
                if keystroke.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            }
            _ => return false,
        }
        true
    }

    /// How many completions show now.
    pub fn choices(&self) -> usize {
        self.completing
            .as_ref()
            .map_or(0, |(_, values)| values.len())
    }

    /// Put a completion into its input, which keeps the keyboard.
    fn choose(&mut self, id: &str, value: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Bound {
            field: Field::Line(state),
            path,
            ..
        }) = self.inputs.get(id)
        {
            let (state, path) = (state.clone(), path.clone());
            state.update(cx, |state, cx| {
                state.set_value(value.clone(), window, cx);
                state.focus(window, cx);
            });
            self.set(&path, Some(Value::from(value)), cx);
        }
        self.lookup += 1;
        self.completing = None;
        cx.notify();
    }

    fn set_new_key(&mut self, table: &str, key: String, cx: &mut Context<Self>) {
        self.new_keys.insert(table.to_string(), key);
        self.inputs.remove(&format!("{table}/+"));
        cx.notify();
    }

    // ------------------------------------------------------------- inputs

    fn completions(&self, path: &[Seg], kind: Kind) -> Vec<String> {
        match kind {
            Kind::ActionId => self.view.action_ids.clone(),
            Kind::BindingTarget => {
                let Some(Seg::Key(context)) = path.get(1) else {
                    return Vec::new();
                };
                let mut targets = vec!["none".to_string()];
                if let Some(found) = self
                    .view
                    .contexts
                    .iter()
                    .find(|candidate| candidate.context.as_str() == context)
                {
                    targets.extend(
                        found
                            .core_actions
                            .iter()
                            .map(|action| action.as_str().to_string()),
                    );
                    if found.configured_actions {
                        targets.extend(self.view.action_ids.iter().cloned());
                    }
                }
                targets
            }
            _ => Vec::new(),
        }
    }

    /// Close the completions of an input that lost the keyboard. A click on
    /// one of them takes the keyboard first, so wait for the click.
    fn left_input(&mut self, id: String, cx: &mut Context<Self>) {
        let shown = self.shown;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(200))
                .await;
            this.update(cx, |this, cx| {
                if this
                    .completing
                    .as_ref()
                    .is_some_and(|(open, _)| *open == id && this.shown == shown)
                {
                    this.completing = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// The text of an input changed or it got the keyboard: complete it.
    fn complete(&mut self, path: Vec<Seg>, kind: Kind, text: String, cx: &mut Context<Self>) {
        let id = schema::id(&path);
        self.shown += 1;
        if kind == Kind::Path {
            self.choice = None;
            self.completing = Some((id.clone(), Vec::new()));
            self.lookup += 1;
            let lookup = self.lookup;
            cx.spawn(async move |this, cx| {
                let found = cx
                    .background_spawn(async move { path_suggestions_for_input(&text) })
                    .await;
                this.update(cx, |this, cx| {
                    let is_latest = this.lookup == lookup;
                    if let Some((current, values)) = &mut this.completing {
                        if is_latest && *current == id {
                            *values = found.into_iter().map(|path| path.value).collect();
                            cx.notify();
                        }
                    }
                })
                .ok();
            })
            .detach();
            return;
        }
        let needle = text.to_lowercase();
        let values = self
            .completions(&path, kind)
            .into_iter()
            .filter(|value| value != &text && value.contains(&needle))
            .collect();
        self.choice = None;
        self.completing = Some((id, values));
        cx.notify();
    }

    fn input_changed(&mut self, path: &[Seg], kind: Kind, text: String, cx: &mut Context<Self>) {
        let required = matches!(path.last(), Some(Seg::Index(_)))
            || matches!(kind, Kind::BindingTarget)
            || self.is_required(path);
        let value = match kind {
            Kind::NewKey => {
                let table = schema::id(&path[..path.len() - 1]);
                self.new_keys.insert(table, text);
                cx.notify();
                return;
            }
            Kind::Number => match text.trim() {
                "" => None,
                text => match (text.parse::<i64>(), text.parse::<f64>()) {
                    (Ok(whole), _) => Some(Value::from(whole)),
                    (_, Ok(number)) => Some(Value::from(number)),
                    // Keep the text as it is; the save explains the problem.
                    _ => Some(Value::from(text)),
                },
            },
            _ if text.is_empty() && !required => None,
            _ => Some(Value::from(text.clone())),
        };
        self.set(path, value, cx);
        self.complete(path.to_vec(), kind, text, cx);
    }

    /// True when the schema wants this key even with an empty value.
    fn is_required(&self, path: &[Seg]) -> bool {
        let root = &self.view.schema;
        let mut current = schema::resolve(root, root);
        for (index, seg) in path.iter().enumerate() {
            let last = index + 1 == path.len();
            let next = match seg {
                Seg::Index(_) => current.get("items").cloned(),
                Seg::Key(key) => {
                    let mut sources = vec![current.clone()];
                    sources.extend(
                        schema::variants(&current)
                            .into_iter()
                            .map(|(_, schema)| schema),
                    );
                    if last {
                        return sources
                            .iter()
                            .any(|source| schema::is_required(source, key));
                    }
                    sources
                        .iter()
                        .find_map(|source| source["properties"].get(key).cloned())
                }
            };
            let Some(next) = next else { return false };
            current = schema::resolve(&next, root);
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    fn input(
        &mut self,
        path: &[Seg],
        kind: Kind,
        value: &str,
        placeholder: &'static str,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = schema::id(path);
        if !self.inputs.contains_key(&id) {
            let owned = path.to_vec();
            let value = value.to_string();
            let bound = if is_multiline(path) {
                let rows = value.lines().count().clamp(3, 14);
                let state = cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .rows(rows)
                        .default_value(value)
                });
                let subscription = cx.subscribe(&state, move |this, state, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = state.read(cx).value().to_string();
                        this.input_changed(&owned, kind, text, cx);
                    }
                });
                Bound {
                    path: path.to_vec(),
                    field: Field::Lines(state),
                    _subscription: subscription,
                }
            } else {
                let state = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(placeholder)
                        .default_value(value)
                });
                let subscription = cx.subscribe(&state, move |this, state, event, cx| {
                    let text = state.read(cx).value().to_string();
                    match event {
                        InputEvent::Change => this.input_changed(&owned, kind, text, cx),
                        InputEvent::Focus => this.complete(owned.clone(), kind, text, cx),
                        InputEvent::Blur => this.left_input(schema::id(&owned), cx),
                        _ => {}
                    }
                });
                Bound {
                    path: path.to_vec(),
                    field: Field::Line(state),
                    _subscription: subscription,
                }
            };
            self.inputs.insert(id.clone(), bound);
        }

        let choices = match &self.completing {
            Some((current, values)) if *current == id => values.clone(),
            _ => Vec::new(),
        };
        let field = match &self.inputs[&id].field {
            Field::Line(state) => plain_input(state).into_any_element(),
            Field::Lines(state) => Textarea::new(state)
                .appearance(false)
                .bordered(false)
                .into_any_element(),
        };
        let path = path.to_vec();
        div()
            .flex_1()
            .min_w(rems(8.))
            .max_w(rems(40.))
            .child(
                div()
                    .px(rems(0.45))
                    .py(rems(0.1))
                    .bg(palette.surface)
                    .outlined(palette)
                    .when(kind != Kind::Text, |field| {
                        field.font_family(MONO).text_size(rems(0.8))
                    })
                    .when(is_multiline(&path), |field| {
                        field.font_family(MONO).text_size(rems(0.8))
                    })
                    .child(field),
            )
            .when(!choices.is_empty(), |field| {
                field.child(
                    div()
                        .id("choices")
                        .mt(rems(0.2))
                        .card(palette)
                        .max_h(rems(13.))
                        .overflow_y_scroll()
                        .track_scroll(&self.choice_scroll)
                        .py(rems(0.2))
                        .children(choices.into_iter().enumerate().map(|(index, choice)| {
                            let id = id.clone();
                            picker_row(index, Some(index) == self.choice, palette)
                                .font_family(MONO)
                                .text_size(rems(0.76))
                                .child(choice.clone())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.choose(&id, choice.clone(), window, cx);
                                }))
                        })),
                )
            })
            .into_any_element()
    }

    // --------------------------------------------------------------- form

    fn segments(
        &self,
        id: String,
        options: Vec<(String, Option<Value>)>,
        current: Option<&Value>,
        path: &[Seg],
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = *palette;
        div()
            .flex()
            .flex_wrap()
            .gap(rems(0.3))
            .children(
                options
                    .into_iter()
                    .enumerate()
                    .map(|(index, (label, value))| {
                        let on = current == value.as_ref();
                        let path = path.to_vec();
                        button(SharedString::from(format!("{id}-{index}")), &palette)
                            .when(on, |segment| {
                                segment.bg(palette.select).text_color(palette.select_ink)
                            })
                            .child(label)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set(&path, value.clone(), cx);
                            }))
                    }),
            )
            .into_any_element()
    }

    /// The control for one value, chosen from its schema.
    #[allow(clippy::too_many_arguments)]
    fn control(
        &mut self,
        path: &[Seg],
        raw: &Value,
        required: bool,
        filter: &str,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let root = self.view.schema.clone();
        let schema = schema::resolve(raw, &root);
        let value = schema::get(&self.draft, path).cloned();
        let id = schema::id(path);
        let options = schema::enum_options(&schema);
        if !options.is_empty() {
            let mut choices = Vec::new();
            if !required {
                choices.push(("Default".to_string(), None));
            }
            choices.extend(
                options
                    .into_iter()
                    .map(|option| (option.clone(), Some(Value::from(option)))),
            );
            return self.segments(id, choices, value.as_ref(), path, palette, cx);
        }
        match schema::text(&schema, "type") {
            Some("boolean") => {
                let mut choices = Vec::new();
                if !required {
                    choices.push(("Default".to_string(), None));
                }
                choices.push(("On".to_string(), Some(Value::Bool(true))));
                choices.push(("Off".to_string(), Some(Value::Bool(false))));
                self.segments(id, choices, value.as_ref(), path, palette, cx)
            }
            Some("integer" | "number") => {
                let text = value.map(|value| value.to_string()).unwrap_or_default();
                self.input(path, Kind::Number, &text, "Default", palette, window, cx)
            }
            Some("array") => self.list(path, &schema, palette, window, cx),
            Some("object") => {
                if schema.get("properties").is_some() || schema.get("oneOf").is_some() {
                    self.fields(path, &schema, filter, palette, window, cx)
                } else {
                    self.table(path, &schema, palette, window, cx)
                }
            }
            _ => {
                let text = value
                    .as_ref()
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let kind = string_kind(path);
                let placeholder = if kind == Kind::Path { "~/path" } else { "" };
                self.input(path, kind, &text, placeholder, palette, window, cx)
            }
        }
    }

    /// The fields of an object, with the variant switch of a tagged union.
    fn fields(
        &mut self,
        path: &[Seg],
        schema: &Value,
        filter: &str,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let root = self.view.schema.clone();
        let variants = schema::variants(schema);
        let current = schema::get(&self.draft, path)
            .and_then(|value| value.get("type"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let mut children = Vec::new();
        if !variants.is_empty() {
            let palette = *palette;
            children.push(
                div()
                    .flex()
                    .gap(rems(0.3))
                    .children(variants.iter().map(|(name, _)| {
                        let (name, path, schema) = (name.clone(), path.to_vec(), schema.clone());
                        let on = current.as_ref() == Some(&name);
                        button(
                            SharedString::from(format!("{}-{name}", schema::id(&path))),
                            &palette,
                        )
                        .when(on, |segment| {
                            segment.bg(palette.select).text_color(palette.select_ink)
                        })
                        .child(name.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            // Starting over would drop the command and its
                            // arguments.
                            if on {
                                return;
                            }
                            let old = schema::get(&this.draft, &path).cloned().unwrap_or_default();
                            let next =
                                schema::switch_variant(&old, &name, &schema, &this.view.schema);
                            this.restructure(&path, Some(next), cx);
                        }))
                    }))
                    .into_any_element(),
            );
        }
        let mut sources = vec![schema.clone()];
        sources.extend(
            variants
                .into_iter()
                .filter(|(name, _)| current.as_ref() == Some(name))
                .map(|(_, variant)| variant),
        );
        let tagged = sources.len() > 1 || !schema::variants(schema).is_empty();
        for source in sources {
            for (key, child) in schema::properties(&source) {
                if tagged && key == "type" {
                    continue;
                }
                if !schema::matches(&key, &child, &root, filter, 0) {
                    continue;
                }
                let mut path = path.to_vec();
                path.push(Seg::Key(key.clone()));
                let required = schema::is_required(&source, &key);
                children
                    .push(self.field(&path, &key, &child, required, filter, palette, window, cx));
            }
        }
        div()
            .flex()
            .flex_col()
            .gap(rems(0.7))
            .children(children)
            .into_any_element()
    }

    /// One labeled setting with its description and a reset button.
    #[allow(clippy::too_many_arguments)]
    fn field(
        &mut self,
        path: &[Seg],
        name: &str,
        raw: &Value,
        required: bool,
        filter: &str,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let root = self.view.schema.clone();
        let schema = schema::resolve(raw, &root);
        let kind = schema::text(&schema, "type").unwrap_or_default();
        let nested = kind == "object"
            || (kind == "array"
                && schema::text(&schema::resolve(&schema["items"], &root), "type")
                    == Some("object"));
        let is_set = schema::get(&self.draft, path).is_some();
        let id = schema::id(path);
        let is_open = !nested
            || self
                .open
                .get(&id)
                .copied()
                .unwrap_or(is_set || !filter.is_empty());
        let title = schema::text(&schema, "title").unwrap_or(name).to_string();
        let help = schema::text(&schema, "description").map(str::to_string);
        let deprecated = help
            .as_deref()
            .is_some_and(|help| help.contains("Deprecated"));

        let header = div()
            .id(SharedString::from(format!("header-{id}")))
            .flex()
            .items_center()
            .gap(rems(0.5))
            .when(nested, |header| {
                let id = id.clone();
                header
                    .cursor(CursorStyle::PointingHand)
                    .child(icon(if is_open { "\u{f0d7}" } else { "\u{f0da}" }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open.insert(id.clone(), !is_open);
                        cx.notify();
                    }))
            })
            .child(div().font_weight(FontWeight::BOLD).child(title))
            .child(
                div()
                    .font_family(MONO)
                    .text_size(rems(0.7))
                    .text_color(palette.muted)
                    .child(name.to_string()),
            )
            .when(is_set, |header| {
                header.child(div().size(rems(0.45)).rounded_full().bg(palette.accent))
            })
            .when(deprecated, |header| {
                header.child(
                    div()
                        .text_size(rems(0.68))
                        .px(rems(0.3))
                        .bg(palette.wait)
                        .text_color(gpui::black())
                        .child("deprecated"),
                )
            })
            .when(is_set && !required, |header| {
                let path = path.to_vec();
                header.child(
                    div()
                        .id(SharedString::from(format!("reset-{id}")))
                        .text_size(rems(0.72))
                        .text_color(palette.muted)
                        .cursor(CursorStyle::PointingHand)
                        .hover(|style| style.text_color(palette.error_ink))
                        .child("Reset")
                        .tooltip(tip("Remove this key from the file, so the default applies"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.restructure(&path, None, cx);
                        })),
                )
            });
        let body = is_open.then(|| {
            let control = self.control(path, raw, required, filter, palette, window, cx);
            div()
                .flex()
                .flex_col()
                .gap(rems(0.3))
                .children(help.map(|help| {
                    div()
                        .max_w(rems(46.))
                        .text_size(rems(0.78))
                        .text_color(palette.muted)
                        .child(help)
                }))
                .child(control)
        });
        div()
            .flex()
            .flex_col()
            .gap(rems(0.2))
            .when(nested, |field| {
                field
                    .pl(rems(0.7))
                    .border_l_2()
                    .border_color(palette.hairline)
            })
            .child(header)
            .children(body)
            .into_any_element()
    }

    fn list(
        &mut self,
        path: &[Seg],
        schema: &Value,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let root = self.view.schema.clone();
        let item_schema = schema::resolve(&schema["items"], &root);
        let objects = schema::text(&item_schema, "type") == Some("object");
        let items = schema::get(&self.draft, path)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let count = items.len();
        let mut children = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let mut item_path = path.to_vec();
            item_path.push(Seg::Index(index));
            let id = schema::id(&item_path);
            let tools = self.item_tools(path, &items, index, objects, palette, cx);
            if !objects {
                let control = self.control(&item_path, &item_schema, true, "", palette, window, cx);
                children.push(
                    div()
                        .flex()
                        .items_start()
                        .gap(rems(0.4))
                        .child(control)
                        .child(tools)
                        .into_any_element(),
                );
                continue;
            }
            let is_open = self.open.get(&id).copied().unwrap_or(false);
            let body = is_open.then(|| {
                div()
                    .p(rems(0.7))
                    .border_t_1()
                    .border_color(palette.hairline)
                    .child(self.fields(&item_path, &item_schema, "", palette, window, cx))
            });
            let glyph = item
                .get("icon")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            children.push(
                div()
                    .outlined(palette)
                    .bg(palette.surface)
                    .child(
                        div()
                            .id(SharedString::from(format!("item-{id}")))
                            .flex()
                            .items_center()
                            .gap(rems(0.5))
                            .px(rems(0.6))
                            .py(rems(0.2))
                            .cursor(CursorStyle::PointingHand)
                            .child(icon(if is_open { "\u{f0d7}" } else { "\u{f0da}" }))
                            .child(icon(glyph))
                            .child(
                                div()
                                    .flex_1()
                                    .font_weight(FontWeight::BOLD)
                                    .child(item_title(item, index)),
                            )
                            .child(tools)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open.insert(id.clone(), !is_open);
                                cx.notify();
                            })),
                    )
                    .children(body)
                    .into_any_element(),
            );
        }
        let mut new_path = path.to_vec();
        new_path.push(Seg::Index(count));
        let fresh = schema::initial(&item_schema, &root);
        children.push(
            div()
                .flex()
                .child(
                    button(
                        SharedString::from(format!("add-{}", schema::id(path))),
                        palette,
                    )
                    .child("+ Add")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open.insert(schema::id(&new_path), true);
                        this.restructure(&new_path, Some(fresh.clone()), cx);
                    })),
                )
                .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(rems(0.4))
            .children(children)
            .into_any_element()
    }

    /// Let the open cards of the list at `path` follow their items.
    fn move_open(&mut self, path: &[Seg], place: impl Fn(usize) -> Option<usize>) {
        let prefix = {
            let mut first = path.to_vec();
            first.push(Seg::Index(0));
            schema::id(&first).trim_end_matches('0').to_string()
        };
        self.open = std::mem::take(&mut self.open)
            .into_iter()
            .filter_map(|(id, open)| {
                let Some(rest) = id.strip_prefix(&prefix) else {
                    return Some((id, open));
                };
                let (item, below) = rest
                    .split_once('/')
                    .map_or((rest, None), |(item, below)| (item, Some(below)));
                let item = place(item.parse().ok()?)?;
                Some(match below {
                    Some(below) => (format!("{prefix}{item}/{below}"), open),
                    None => (format!("{prefix}{item}"), open),
                })
            })
            .collect();
    }

    /// Move, copy and remove buttons of a list item.
    fn item_tools(
        &self,
        path: &[Seg],
        items: &[Value],
        index: usize,
        objects: bool,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("{}-{index}", schema::id(path));
        // `place` gives the new place of an item, so open cards stay open.
        let mut tools = Vec::new();
        let mut tool = |name: &str,
                        glyph: &'static str,
                        hint: &'static str,
                        next: Vec<Value>,
                        place: fn(usize, usize) -> Option<usize>| {
            let path = path.to_vec();
            tools.push(
                button(SharedString::from(format!("{name}-{id}")), palette)
                    .child(glyph)
                    .tooltip(tip(hint))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.move_open(&path, |item| place(item, index));
                        let next = (!next.is_empty()).then(|| Value::Array(next.clone()));
                        this.restructure(&path, next, cx);
                    })),
            );
        };
        let swapped = |other: usize| {
            let mut next = items.to_vec();
            next.swap(index, other);
            next
        };
        if index > 0 {
            tool("up", "↑", "Move up", swapped(index - 1), |item, index| {
                Some(match item {
                    item if item == index => index - 1,
                    item if item + 1 == index => index,
                    item => item,
                })
            });
        }
        if index + 1 < items.len() {
            tool(
                "down",
                "↓",
                "Move down",
                swapped(index + 1),
                |item, index| {
                    Some(match item {
                        item if item == index => index + 1,
                        item if item == index + 1 => index,
                        item => item,
                    })
                },
            );
        }
        if objects {
            let mut next = items.to_vec();
            next.insert(index + 1, items[index].clone());
            tool("copy", "+", "Duplicate", next, |item, index| {
                Some(if item > index { item + 1 } else { item })
            });
        }
        let mut next = items.to_vec();
        next.remove(index);
        tool("remove", "×", "Remove", next, |item, index| match item {
            item if item == index => None,
            item if item > index => Some(item - 1),
            item => Some(item),
        });
        div()
            .flex_none()
            .flex()
            .gap(rems(0.25))
            .children(tools)
            .into_any_element()
    }

    /// A table with free keys, such as the chords of one keybinding context.
    fn table(
        &mut self,
        path: &[Seg],
        schema: &Value,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let table = schema::id(path);
        let value_schema = schema
            .get("additionalProperties")
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or_else(|| serde_json::json!({ "type": "string" }));
        let entries = schema::get(&self.draft, path)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let chords = matches!(path.first(), Some(Seg::Key(key)) if key == "keybindings");
        let defaults = match (chords, path.get(1)) {
            (true, Some(Seg::Key(context))) => self
                .view
                .contexts
                .iter()
                .find(|candidate| candidate.context.as_str() == context)
                .map(|context| {
                    context
                        .defaults
                        .iter()
                        .map(|binding| (binding.chord.clone(), binding.target.clone()))
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let mut children = Vec::new();
        if !defaults.is_empty() {
            let palette = *palette;
            children.push(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(rems(0.3))
                    .children(defaults.into_iter().map(|(chord, target)| {
                        let overridden = entries.contains_key(&chord);
                        let table = table.clone();
                        div()
                            .id(SharedString::from(format!("default-{table}-{chord}")))
                            .px(rems(0.35))
                            .border_1()
                            .border_color(palette.hairline)
                            .rounded(px(3.))
                            .font_family(MONO)
                            .text_size(rems(0.68))
                            .text_color(palette.muted)
                            .cursor(CursorStyle::PointingHand)
                            .hover(move |style| style.border_color(palette.muted))
                            .when(overridden, |chip| chip.line_through())
                            .child(format!("{chord} {target}"))
                            .tooltip(tip(format!("Built in. Click to override {chord}")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_new_key(&table, chord.clone(), cx);
                            }))
                    }))
                    .into_any_element(),
            );
        }
        for key in entries.keys() {
            let mut entry = path.to_vec();
            entry.push(Seg::Key(key.clone()));
            let control = self.control(&entry, &value_schema, true, "", palette, window, cx);
            children.push(
                div()
                    .flex()
                    .items_start()
                    .gap(rems(0.5))
                    .child(
                        div()
                            .flex_none()
                            .min_w(rems(7.))
                            .font_family(MONO)
                            .text_size(rems(0.8))
                            .pt(rems(0.15))
                            .child(key.clone()),
                    )
                    .child(control)
                    .child(
                        button(
                            SharedString::from(format!("remove-{}", schema::id(&entry))),
                            palette,
                        )
                        .child("×")
                        .tooltip(tip("Remove"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.restructure(&entry, None, cx);
                        })),
                    )
                    .into_any_element(),
            );
        }

        let new_key = self.new_keys.get(&table).cloned().unwrap_or_default();
        let taken = entries.contains_key(&new_key);
        let mut key_path = path.to_vec();
        key_path.push(Seg::key("+"));
        let placeholder = if chords { "ctrl+k" } else { "key" };
        let key_input = self.input(
            &key_path,
            Kind::NewKey,
            &new_key,
            placeholder,
            palette,
            window,
            cx,
        );
        let recording = self.recording.as_deref() == Some(table.as_str());
        let ready = !new_key.is_empty() && !taken;
        let root = self.view.schema.clone();
        let mut target = path.to_vec();
        target.push(Seg::Key(new_key));
        children.push(
            div()
                .flex()
                .items_start()
                .gap(rems(0.4))
                .child(div().w(rems(12.)).flex().child(key_input))
                .when(chords, |line| {
                    let table = table.clone();
                    line.child(
                        button(SharedString::from(format!("record-{table}")), palette)
                            .when(recording, |record| {
                                record.bg(palette.wait).text_color(gpui::black())
                            })
                            .child(if recording {
                                "Press a key…"
                            } else {
                                "Record"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.recording = (!recording).then(|| table.clone());
                                cx.notify();
                            })),
                    )
                })
                .child(
                    button(SharedString::from(format!("add-{table}")), palette)
                        .when(!ready, |add| add.opacity(0.45))
                        .child(if taken { "Already there" } else { "+ Add" })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if ready {
                                this.new_keys.remove(&table);
                                let value = schema::initial(&value_schema, &root);
                                this.restructure(&target, Some(value), cx);
                            }
                        })),
                )
                .into_any_element(),
        );
        div()
            .flex()
            .flex_col()
            .gap(rems(0.35))
            .children(children)
            .into_any_element()
    }

    // ------------------------------------------------------------- screen

    fn sections(&self, filter: &str) -> Vec<(String, Value)> {
        let rank = |name: &str| {
            SECTION_ORDER
                .iter()
                .position(|candidate| *candidate == name)
                .unwrap_or(SECTION_ORDER.len())
        };
        let root = &self.view.schema;
        let mut sections = schema::properties(root)
            .into_iter()
            .filter(|(name, _)| name != "$schema")
            .filter(|(name, section)| schema::matches(name, section, root, filter, 0))
            .collect::<Vec<_>>();
        sections.sort_by_key(|(name, _)| rank(name));
        sections
    }

    fn header(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let dirty = self.is_dirty(cx);
        let tab = |id: &'static str, label: &'static str, tab: Tab| {
            button(id, palette)
                .when(self.tab == tab, |button| {
                    button.bg(palette.select).text_color(palette.select_ink)
                })
                .child(label)
        };
        let form = tab("tab-form", "Form", Tab::Form)
            .on_click(cx.listener(|this, _, window, cx| this.switch_tab(Tab::Form, window, cx)));
        let toml = tab("tab-toml", "TOML", Tab::Toml)
            .on_click(cx.listener(|this, _, window, cx| this.switch_tab(Tab::Toml, window, cx)));
        div()
            .relative()
            .flex_none()
            .h(HEADER)
            .child(jaw(Jaw::Upper, *palette).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(TEETH)
                    .px(rems(1.))
                    .flex()
                    .items_center()
                    .gap(rems(0.6))
                    .text_color(palette.gator_ink)
                    .child(
                        div()
                            .text_size(rems(1.2))
                            .font_weight(FontWeight::BOLD)
                            .child("Settings"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO)
                            .text_size(rems(0.72))
                            .child(navgator::content::display_path_for_user(&self.view.file)),
                    )
                    .child(form)
                    .child(toml)
                    .child(
                        button("discard", palette)
                            .when(!dirty, |button| button.opacity(0.5))
                            .child("Discard")
                            .on_click(cx.listener(|this, _, window, cx| this.discard(window, cx))),
                    )
                    .child(
                        button("save", palette)
                            .when(!dirty, |button| button.opacity(0.5))
                            .when(dirty, |button| {
                                button.bg(palette.accent).text_color(palette.accent_ink)
                            })
                            .child(if self.saving {
                                "Saving…"
                            } else {
                                "Save ⌘S"
                            })
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    )
                    .child(
                        button("close", palette)
                            .child("Close")
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    ),
            )
    }

    fn notes(&self, palette: &Palette) -> Vec<AnyElement> {
        let mut notes = Vec::new();
        if let Some(status) = &self.status {
            let (fill, ink) = if status.error {
                (palette.error, palette.error_ink)
            } else {
                (palette.hit, palette.ink)
            };
            notes.push(
                div()
                    .px(rems(1.))
                    .py(rems(0.3))
                    .bg(fill)
                    .text_color(ink)
                    .child(status.text.clone())
                    .into_any_element(),
            );
        }
        if !self.view.other_files.is_empty() {
            let files = self
                .view
                .other_files
                .iter()
                .map(|file| navgator::content::display_path_for_user(file))
                .collect::<Vec<_>>()
                .join(", ");
            notes.push(
                div()
                    .px(rems(1.))
                    .py(rems(0.2))
                    .text_size(rems(0.76))
                    .text_color(palette.muted)
                    .child(format!(
                        "navgator also loads {files}. A file later in the load order wins for the same setting."
                    ))
                    .into_any_element(),
            );
        }
        notes
    }

    fn form(
        &mut self,
        palette: &Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let root = self.view.schema.clone();
        let filter = self.filter.read(cx).value().trim().to_lowercase();
        let sections = self.sections(&filter);
        let nav = div()
            .id("nav")
            .overflow_y_scroll()
            .flex_none()
            .w(rems(13.))
            .h_full()
            .border_r_1()
            .border_color(palette.hairline)
            .p(rems(0.7))
            .flex()
            .flex_col()
            .gap(rems(0.15))
            .child(
                div()
                    .mb(rems(0.4))
                    .px(rems(0.4))
                    .py(rems(0.1))
                    .outlined(palette)
                    .child(plain_input(&self.filter)),
            )
            .children(sections.iter().enumerate().map(|(index, (name, section))| {
                let title = schema::text(&schema::resolve(section, &root), "title")
                    .unwrap_or(name)
                    .to_string();
                let changed = self.draft.get(name) != self.view.values.get(name);
                let raised = palette.raised;
                div()
                    .id(SharedString::from(format!("nav-{name}")))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(rems(0.4))
                    .py(rems(0.1))
                    .text_size(rems(0.88))
                    .cursor(CursorStyle::PointingHand)
                    .hover(move |style| style.bg(raised))
                    .child(title)
                    .when(changed, |link| {
                        link.child(div().size(rems(0.45)).rounded_full().bg(palette.accent))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.scroll.scroll_to_top_of_item(index);
                        cx.notify();
                    }))
            }));
        let empty = sections.is_empty();
        let body = sections
            .into_iter()
            .map(|(name, section)| {
                let schema = schema::resolve(&section, &root);
                let title = schema::text(&schema, "title").unwrap_or(&name).to_string();
                let help = schema::text(&schema, "description").map(str::to_string);
                let path = [Seg::Key(name.clone())];
                // A hit on the section itself shows all of it.
                let inner = if schema::properties(&schema)
                    .iter()
                    .any(|(key, child)| schema::matches(key, child, &root, &filter, 0))
                {
                    filter.as_str()
                } else {
                    ""
                };
                let control = self.control(&path, &section, false, inner, palette, window, cx);
                div()
                    .pb(rems(1.4))
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(rems(0.6))
                            .child(
                                div()
                                    .text_size(rems(1.25))
                                    .font_weight(FontWeight::BOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .font_family(MONO)
                                    .text_size(rems(0.74))
                                    .text_color(palette.muted)
                                    .child(format!("[{name}]")),
                            ),
                    )
                    .children(help.map(|help| {
                        div()
                            .pb(rems(0.5))
                            .text_size(rems(0.8))
                            .text_color(palette.muted)
                            .child(help)
                    }))
                    .child(control)
            })
            .collect::<Vec<_>>();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(nav)
            .child(
                div()
                    .id("settings-form")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .p(rems(1.))
                    .when(empty, |form| {
                        form.child(
                            div()
                                .text_color(palette.muted)
                                .child(format!("No setting matches \"{filter}\".")),
                        )
                    })
                    .children(body),
            )
            .into_any_element()
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::get(cx);
        let body = match self.tab {
            Tab::Form => self.form(&palette, window, cx),
            Tab::Toml => div()
                .flex_1()
                .min_h_0()
                .p(rems(0.6))
                .font_family(MONO)
                .text_size(rems(0.85))
                .child(
                    Editor::new(&self.toml)
                        .h(relative(1.))
                        .appearance(false)
                        .bordered(false),
                )
                .into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.surface)
            .child(self.header(&palette, cx))
            .children(self.notes(&palette))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::{item_title, string_kind, Kind};
    use crate::schema::Seg;
    use serde_json::json;

    fn path(text: &str) -> Vec<Seg> {
        text.split('/')
            .map(|part| part.parse().map_or_else(|_| Seg::key(part), Seg::Index))
            .collect()
    }

    #[test]
    fn values_complete_by_where_they_sit() {
        assert_eq!(string_kind(&path("paths/index_folders/0")), Kind::Path);
        assert_eq!(string_kind(&path("sort/ignore/recents/0")), Kind::Path);
        assert_eq!(string_kind(&path("actions/picker/2")), Kind::ActionId);
        assert_eq!(
            string_kind(&path("keybindings/navigator/ctrl+k")),
            Kind::BindingTarget
        );
        assert_eq!(
            string_kind(&path("actions/items/0/current_dir")),
            Kind::Path
        );
        assert_eq!(string_kind(&path("actions/items/0/label")), Kind::Text);
    }

    #[test]
    fn list_items_show_their_name_and_type() {
        assert_eq!(
            item_title(&json!({ "label": "Mine", "type": "command" }), 0),
            "Mine · command"
        );
        assert_eq!(item_title(&json!({}), 2), "Item 3");
    }
}
