//! What a section is made of: titles, notes and rows. A row says what each key
//! does with it, so the mouse, the keyboard and the search agree.

use super::{
    editor::{remove, Edit},
    offers::run,
    open_folder, Page, Section, SettingsEvent,
};
use crate::{choice::Pick, setting::Setting, shell::form::words::plain, ui::Does};
use gpui::{Context, SharedString, Window};
use navgator_core::{
    command::{Chord, Command},
    config::Config,
    item::Icon,
    problem::Problem,
};
use serde_json::Value;
use std::{collections::BTreeMap, rc::Rc};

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

/// Set one value that follows from the one of that moment.
pub fn adjust(
    what: String,
    path: &'static str,
    value: impl Fn(&Config) -> Result<Value, Problem> + 'static,
) -> Act {
    act(move |page, cx| {
        let result = page.host.adjust(&what, path, &value);
        page.did(result, cx);
    })
}

/// Turn off what is on, or turn it on again. The list at `path` has the names
/// of all that is off.
pub fn turn(
    name: &str,
    path: &'static str,
    id: String,
    on: bool,
    off: fn(&Config) -> &[String],
) -> Act {
    adjust(format!("{name}: {}", if on { "off" } else { "on" }), path, move |config| {
        let others = off(config).iter().filter(|have| **have != id);
        Ok(others.chain(on.then_some(&id)).cloned().collect())
    })
}

/// Leave it to the shell.
pub fn does(does: impl Into<Does>) -> Act {
    let does = does.into();
    Rc::new(move |_, window, cx| run(does.clone(), window, cx))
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

/// A heading that can fold what is below it.
pub struct Group {
    /// It stays the same while the app runs.
    pub key: SharedString,
    pub title: &'static str,
    pub note: &'static str,
    /// What is in it, such as "12 commands".
    pub holds: String,
    /// Until the user says something else.
    pub open: bool,
}

/// A section while it is written.
#[derive(Default)]
pub struct Parts {
    pub all: Vec<Part>,
    /// The rows that a fold holds back, each with its heading.
    pub hidden: Vec<(SharedString, SharedString)>,
    folds: BTreeMap<SharedString, bool>,
    /// Nothing folds.
    flat: bool,
}

impl Parts {
    pub fn new(folds: BTreeMap<SharedString, bool>, flat: bool) -> Self {
        Self { folds, flat, ..Self::default() }
    }

    /// Rows below a heading that folds. Without rows there is no heading. Gives
    /// whether they show.
    pub fn fold(&mut self, group: Group, rows: Vec<Row>) -> bool {
        if rows.is_empty() {
            return false;
        }
        if self.flat {
            self.group(group.title, group.note, rows.into_iter());
            return true;
        }
        let key = group.key;
        let open = self.folds.get(&key).copied().unwrap_or(group.open);
        let heading = key.clone();
        let turn = act(move |page, cx| page.fold(&heading, !open, cx));
        let bad = !open && rows.iter().any(|row| row.problem.is_some());
        self.row(
            Row::new(key.clone(), group.title)
                .about(group.note)
                .value(group.holds)
                .control(Control::Fold { open, bad })
                .enter(turn),
        );
        for row in rows {
            match open {
                true => self.row(Row { within: Some(key.clone()), ..row }),
                false => self.hidden.push((row.key, key.clone())),
            }
        }
        open
    }

    pub fn title(&mut self, title: impl Into<SharedString>, note: &'static str) {
        self.all.push(Part::Title(title.into(), note.into()));
    }

    pub fn note(&mut self, text: impl Into<SharedString>) {
        self.all.push(Part::Note(text.into()));
    }

    pub fn row(&mut self, row: Row) {
        self.all.push(Part::Row(Box::new(row)));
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
    /// The row is a heading. Something is wrong below it, out of sight.
    Fold {
        open: bool,
        bad: bool,
    },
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
    /// The text is of the plugin, also where the row is an entry of the user.
    pub ours: bool,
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
    /// Back to the default.
    pub reset: Option<Act>,
    /// The heading that can fold it away.
    pub within: Option<SharedString>,
    /// More that a click can do.
    pub more: Vec<(SharedString, Act)>,
    /// `more` shows without the selection too.
    pub always: bool,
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
                let result = remove(&page.host, &what, list, &gone);
                page.did(result, cx);
            }));
        Self { entry: Some(Entry { list, at, was: was.clone() }), ..row }
    }

    /// What has no form on this page. It says how many there are and opens the
    /// config file.
    pub fn in_the_file(key: &'static str, label: &'static str, holds: String) -> Self {
        let row = Self::new(key, label).sign(Command::OpenConfig.icon()).value(holds);
        row.words(format!("{key} toml")).button("Config file", does(Command::OpenConfig))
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

    /// A setting with all that the table says of it.
    pub fn setting(setting: &Setting, config: &Config) -> Self {
        let row = Self::new(setting.path, setting.title).about(setting.about).words(setting.words);
        let choices = setting.choices(config);
        let on = choices.iter().position(|choice| choice.row.on).unwrap_or(0);
        let mut acts = choices.into_iter().filter_map(|choice| match choice.pick {
            Pick::Set { path, value, what } => {
                Some((choice.row.label, set(what, path.into(), value)))
            }
            _ => None,
        });
        match setting.is_on(config) {
            Some(on) => match acts.next() {
                Some((_, turn)) => row.switch(on, turn),
                None => row,
            },
            None => row.control(Control::Choice { all: acts.collect(), on }),
        }
    }

    /// The values of the setting that is the key of the row, by their names,
    /// and the one of now.
    pub fn choice(self, all: Vec<(SharedString, Value)>, now: &Value) -> Self {
        let on = all.iter().position(|(_, value)| value == now).unwrap_or(0);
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

    /// The keys that it has.
    pub fn chords(&self) -> &[Key] {
        match &self.control {
            Control::Keys(keys) => keys,
            _ => &[],
        }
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

    /// What it does in one sentence, and how. What the user wrote stays as it is.
    pub fn says(&self) -> (String, String) {
        match self.entry.is_some() && !self.ours {
            true => (self.about.to_string(), String::new()),
            false => plain(&self.about),
        }
    }

    /// What left and right do.
    pub fn turn(&self, by: isize) -> Option<Act> {
        match &self.control {
            Control::Switch { turn, .. } => Some(turn.clone()),
            Control::Choice { all, on } => Some(all.get(on.checked_add_signed(by)?)?.1.clone()),
            Control::Step { less, more, .. } => Some(if by < 0 { less } else { more }.clone()),
            Control::Themes => Some(act(move |page, cx| page.next_theme(by, cx))),
            Control::Fold { open, .. } if *open == (by < 0) => self.enter.clone(),
            _ => None,
        }
    }
}
