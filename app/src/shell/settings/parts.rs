//! What a section is made of: titles, notes and rows. A row says what each key
//! does with it, so the mouse, the keyboard and the search agree.

use super::{
    editor::{remove, Edit},
    open_folder, Page, Section, SettingsEvent,
};
use gpui::{Context, SharedString, Window};
use navgator_core::{command::Chord, item::Icon, problem::Problem};
use serde_json::{json, Value};
use std::rc::Rc;

/// What a key or a click does. The keyboard finds its place again after it.
pub type Act = Rc<dyn Fn(&mut Page, &mut Window, &mut Context<Page>)>;

pub fn act(work: impl Fn(&mut Page, &mut Context<Page>) + 'static) -> Act {
    Rc::new(move |page, _, cx| work(page, cx))
}

/// Open this form below the row.
pub fn edit(edit: Edit) -> Act {
    Rc::new(move |page, window, cx| page.edit(edit.clone(), window, cx))
}

pub fn show(section: Section) -> Act {
    Rc::new(move |page, window, cx| page.open(section, window, cx))
}

/// Set one value of the config. `what` is for the undo.
pub fn set(what: String, path: SharedString, value: Value) -> Act {
    act(move |page, cx| page.set(&what, &path, value.clone(), cx))
}

pub fn show_folder(path: String) -> Act {
    act(move |_, cx| cx.emit(SettingsEvent::Do(open_folder(path.clone()))))
}

#[derive(Clone)]
pub enum Part {
    Title(SharedString, SharedString),
    Note(SharedString),
    Row(Box<Row>),
}

impl Part {
    pub fn row(&self) -> Option<&Row> {
        match self {
            Self::Row(row) => Some(row),
            _ => None,
        }
    }
}

/// A section while it is written.
#[derive(Default)]
pub struct Parts(pub Vec<Part>);

impl Parts {
    pub fn title(&mut self, title: impl Into<SharedString>, note: &'static str) {
        self.0.push(Part::Title(title.into(), note.into()));
    }

    pub fn note(&mut self, text: impl Into<SharedString>) {
        self.0.push(Part::Note(text.into()));
    }

    pub fn row(&mut self, row: Row) {
        self.0.push(Part::Row(Box::new(row)));
    }

    /// The title is only there with rows.
    pub fn group(
        &mut self,
        title: &'static str,
        note: &'static str,
        rows: impl Iterator<Item = Row>,
    ) {
        let mut rows = rows.peekable();
        if rows.peek().is_some() {
            self.title(title, note);
        }
        rows.for_each(|row| self.row(row));
    }
}

#[derive(Clone, Default)]
pub enum Control {
    #[default]
    None,
    /// Side by side; the arrows go from one to the next.
    Choice {
        all: Vec<(SharedString, Act)>,
        on: usize,
    },
    Switch {
        on: bool,
        turn: Act,
    },
    Step {
        text: SharedString,
        less: Act,
        more: Act,
    },
    /// Small drawings of the themes.
    Themes,
    Keys(Vec<Key>),
    /// What Enter does, as a button.
    Button(SharedString),
}

#[derive(Clone)]
pub struct Key {
    pub chord: Chord,
    /// `None` for a key that has to stay.
    pub remove: Option<Act>,
}

/// An entry of a list of the config, as the user sees it.
#[derive(Clone)]
pub struct Entry {
    pub list: &'static str,
    pub at: usize,
    pub was: Value,
}

/// `rule:3`, the key of the row for an entry of `rules`.
pub fn entry_key(list: &str, at: usize) -> String {
    format!("{}:{at}", list.trim_end_matches('s'))
}

#[derive(Clone, Default)]
pub struct Row {
    /// It keeps the selection on the row when others come and go.
    pub key: SharedString,
    /// The selection follows the entry when the list around it changes. It can
    /// move up and down there.
    pub entry: Option<Entry>,
    pub icon: Option<Icon>,
    pub label: SharedString,
    /// The label is a search or a program.
    pub code: bool,
    pub about: SharedString,
    /// Quiet text before the control.
    pub value: SharedString,
    pub control: Control,
    /// Enter, or a click.
    pub enter: Option<Act>,
    pub remove: Option<Act>,
    /// More that a click can do.
    pub more: Vec<(SharedString, Act)>,
    pub problem: Option<Problem>,
    pub loading: bool,
    /// It is there but does nothing now.
    pub off: bool,
    /// More words that find it.
    pub words: String,
}

impl Row {
    pub fn new(key: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self { key: key.into(), label: label.into(), ..Self::default() }
    }

    /// The row of an entry: Enter edits it, and it can go and move.
    pub fn entry(list: &'static str, at: usize, was: &Value, label: String) -> Self {
        let (gone, what) = (was.clone(), format!("Remove {label}"));
        let row = Self::new(entry_key(list, at), label)
            .enter(edit(Edit::Entry(list, was.clone())))
            .remove(act(move |page, cx| {
                let result = remove(&page.edits, &what, list, &gone);
                page.did(result, cx);
            }));
        Self { entry: Some(Entry { list, at, was: was.clone() }), ..row }
    }

    /// Leads to another section.
    pub fn link(key: &'static str, section: Section, about: &'static str) -> Self {
        let row = Self::new(key, section.title()).sign(section.icon());
        row.about(about).button("Show", show(section))
    }

    pub fn sign(mut self, glyph: &str) -> Self {
        self.icon = Icon::glyph(glyph);
        self
    }

    /// Its own icon, when it has one.
    pub fn icon(mut self, icon: Option<Icon>) -> Self {
        self.icon = icon.or(self.icon);
        self
    }

    pub fn about(mut self, about: impl Into<SharedString>) -> Self {
        self.about = about.into();
        self
    }

    pub fn value(mut self, value: impl Into<SharedString>) -> Self {
        self.value = value.into();
        self
    }

    pub fn words(mut self, words: impl Into<String>) -> Self {
        self.words = words.into();
        self
    }

    pub fn control(mut self, control: Control) -> Self {
        self.control = control;
        self
    }

    pub fn switch(self, on: bool, turn: Act) -> Self {
        self.control(Control::Switch { on, turn })
    }

    /// A switch for the setting that is the key of the row.
    pub fn toggle(self, on: bool) -> Self {
        let what = format!("{}: {}", self.label, if on { "off" } else { "on" });
        let turn = set(what, self.key.clone(), json!(!on));
        self.switch(on, turn)
    }

    /// The values of the setting that is the key of the row, by their names.
    pub fn choice(self, all: Vec<(SharedString, Value)>, on: usize) -> Self {
        let all = all.into_iter().map(|(name, value)| {
            let what = format!("{}: {name}", self.label);
            (name, set(what, self.key.clone(), value))
        });
        let all = all.collect();
        self.control(Control::Choice { all, on })
    }

    pub fn button(self, label: impl Into<SharedString>, act: Act) -> Self {
        self.control(Control::Button(label.into())).enter(act)
    }

    pub fn enter(mut self, act: Act) -> Self {
        self.enter = Some(act);
        self
    }

    pub fn remove(mut self, act: Act) -> Self {
        self.remove = Some(act);
        self
    }

    pub fn more(mut self, label: impl Into<SharedString>, act: Act) -> Self {
        self.more.push((label.into(), act));
        self
    }

    /// It has every word.
    pub fn fits(&self, words: &[&str], section: &str) -> bool {
        let text = format!("{} {} {} {section}", self.label, self.about, self.words);
        let text = text.to_lowercase();
        words.iter().all(|word| text.contains(word))
    }

    /// What Enter does, also for a row that only has a control.
    pub fn main(&self) -> Option<Act> {
        self.enter.clone().or_else(|| match &self.control {
            Control::Switch { turn, .. } => Some(turn.clone()),
            Control::Choice { all, on } => Some(all[(on + 1) % all.len()].1.clone()),
            _ => None,
        })
    }

    /// What left and right do.
    pub fn turn(&self, by: isize) -> Option<Act> {
        match &self.control {
            Control::Switch { turn, .. } => Some(turn.clone()),
            Control::Choice { all, on } => Some(all.get(on.checked_add_signed(by)?)?.1.clone()),
            Control::Step { less, more, .. } => Some(if by < 0 { less } else { more }.clone()),
            Control::Themes => Some(act(move |page, cx| page.next_theme(by, cx))),
            _ => None,
        }
    }
}
