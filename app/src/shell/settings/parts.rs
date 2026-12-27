//! What a section is made of: titles, notes and rows. A row says what each key
//! does with it, so the mouse, the keyboard and the search agree.

use super::Page;
use gpui::{Context, SharedString, Window};
use navgator_core::{command::Chord, item::Icon, problem::Problem};
use serde_json::Value;
use std::rc::Rc;

pub type Act = Rc<dyn Fn(&mut Page, &mut Window, &mut Context<Page>)>;

/// Moves an entry in its list, up or down.
pub type Shift = Rc<dyn Fn(&mut Page, isize, &mut Window, &mut Context<Page>)>;

pub fn act(work: impl Fn(&mut Page, &mut Window, &mut Context<Page>) + 'static) -> Act {
    Rc::new(work)
}

pub fn sign(glyph: &str) -> Option<Icon> {
    Some(Icon::Glyph(glyph.to_string()))
}

#[derive(Clone)]
pub enum Part {
    Title(SharedString, SharedString),
    Note(SharedString),
    Row(Box<Row>),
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

#[derive(Clone, Default)]
pub struct Row {
    /// It keeps the selection on the row when others come and go.
    pub key: SharedString,
    /// The entry of the config that it is for. The selection follows it when
    /// the list around it changes.
    pub entry: Value,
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
    /// Up or down in its list.
    pub shift: Option<Shift>,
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
        Self {
            key: key.into(),
            label: label.into(),
            ..Self::default()
        }
    }

    pub fn entry(mut self, entry: Value) -> Self {
        self.entry = entry;
        self
    }

    pub fn icon(mut self, icon: Option<Icon>) -> Self {
        self.icon = icon;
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

    pub fn control(mut self, control: Control) -> Self {
        self.control = control;
        self
    }

    pub fn words(mut self, words: impl Into<String>) -> Self {
        self.words = words.into();
        self
    }

    pub fn enter(
        mut self,
        work: impl Fn(&mut Page, &mut Window, &mut Context<Page>) + 'static,
    ) -> Self {
        self.enter = Some(act(work));
        self
    }

    pub fn remove(
        mut self,
        work: impl Fn(&mut Page, &mut Window, &mut Context<Page>) + 'static,
    ) -> Self {
        self.remove = Some(act(work));
        self
    }

    pub fn more(
        mut self,
        label: impl Into<SharedString>,
        work: impl Fn(&mut Page, &mut Window, &mut Context<Page>) + 'static,
    ) -> Self {
        self.more.push((label.into(), act(work)));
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
            Control::Choice { all, on } => {
                let to = on.checked_add_signed(by)?;
                all.get(to).map(|(_, act)| act.clone())
            }
            Control::Step { less, more, .. } => {
                Some(if by < 0 { less.clone() } else { more.clone() })
            }
            _ => None,
        }
    }
}

impl From<Row> for Part {
    fn from(row: Row) -> Self {
        Self::Row(Box::new(row))
    }
}

pub fn title(text: impl Into<SharedString>) -> Part {
    Part::Title(text.into(), SharedString::default())
}
