//! One thing to pick from a menu or from the `>` search.

use crate::{
    components::MenuRow,
    preview::rows::To,
    setting::{self, Setting},
    shell::{PaneId, Section},
    ui::{Does, Ui},
};
use gpui::SharedString;
use navgator_core::{
    command::{Command, Where},
    config::Config,
    item::{Icon, Item, ItemId},
    plugin::{Action, Effect},
    theme::{Theme, Themes},
};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Does(Does),
    /// Set one value of the config, such as `look.mode`. `what` is for the undo.
    Set {
        path: &'static str,
        value: Value,
        what: String,
    },
    /// Use the theme with this id.
    Theme(String),
    /// Open the settings at this section.
    Settings(Section),
    Copy(String),
    Effect(Effect),
    /// Select this item in the list.
    Go(ItemId),
    /// Take a filter out of the search and put another one in.
    Filter {
        off: Option<String>,
        on: Option<String>,
    },
    /// This action for every selected item.
    Many(Arc<Action>),
    /// Something with the menu of actions, which stays open.
    Action(ActionDo),
    /// Select only the item that the keyboard is on.
    One,
    /// Something with a tab of the preview, by its key, while it shows this
    /// item.
    Tab(PaneId, ItemId, String, TabDo),
}

#[derive(Clone, Debug, PartialEq)]
pub enum TabDo {
    Reload,
    Move(To),
    /// Leave it out for every item.
    Hide,
    /// Keep it in the lower row, or let it go.
    Pin,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ActionDo {
    /// Edit the own action with this id, or a new one.
    Edit(Option<String>),
    /// Hide an action everywhere, or show it again.
    Hide(Action, bool),
    /// Put it before the one above it.
    MoveUp(Action),
    /// Give it a key that works in every app.
    Shortcut(Action),
    /// Show those that are hidden too, or not any more.
    ShowHidden,
}

#[derive(Clone, Debug)]
pub struct Choice {
    pub row: MenuRow,
    pub pick: Pick,
}

pub fn sign(glyph: &str) -> Option<Icon> {
    Icon::glyph(glyph)
}

impl Choice {
    pub fn new(icon: &str, label: impl Into<SharedString>, pick: Pick) -> Self {
        let row = MenuRow { icon: Icon::glyph(icon), label: label.into(), ..MenuRow::default() };
        Self { row, pick }
    }

    /// For the `>` search, where a value stands without the name of its menu.
    fn about(mut self, about: &'static str) -> Self {
        self.row.about = about.into();
        self
    }

    /// A command, or an action for an item, whatever is selected by now.
    pub fn of(does: impl Into<Does>, ui: &Ui) -> Self {
        let does = does.into();
        let (icon, label, key) = (does.icon(), does.title(), ui.key(&does));
        Self { row: MenuRow { icon, label, key, ..MenuRow::default() }, pick: Pick::Does(does) }
    }

    /// The same one in a newer list.
    pub fn id(&self) -> SharedString {
        match &self.pick {
            Pick::Does(does) => does.id(),
            Pick::Action(ActionDo::Hide(action, _)) => Does::action(action.clone(), None).id(),
            Pick::Set { path, value, .. } => format!("{path}={value}").into(),
            Pick::Theme(id) => format!("theme={id}").into(),
            _ => self.row.label.clone(),
        }
    }
}

/// Everything that `>` finds: what the app can do, what can be done with the
/// selected item, and the values of the settings.
pub fn commands(
    config: &Config,
    themes: &Themes,
    actions: &[Action],
    item: Option<Arc<Item>>,
    ui: &Ui,
) -> Vec<Choice> {
    // Moving around needs no search.
    let hidden = [
        Command::Back,
        Command::Commands,
        Command::ContextMenu,
        Command::Up,
        Command::Down,
        // The one for every place says the same.
        Command::LookInside,
    ];
    let mut choices = Command::ALL
        .iter()
        .filter(|command| matches!(command.place(), Where::Always | Where::List))
        .filter(|command| !hidden.contains(command) && !Command::TABS.contains(command))
        .map(|&command| Choice::of(command, ui))
        .collect::<Vec<_>>();
    if let Some(item) = item {
        choices.extend(actions.iter().map(|action| {
            let mut choice = Choice::of(Does::action(action.clone(), Some(Arc::clone(&item))), ui);
            choice.row.about = item.name.clone().into();
            choice
        }));
    }
    let mut named = |about: &'static str, group: Vec<Choice>| {
        choices.extend(group.into_iter().map(|choice| choice.about(about)));
    };
    let now = themes.at(&config.look.theme);
    let theme = |(at, theme): (usize, &Theme)| {
        let on = Some(at) == now;
        let mut choice = Choice::new("\u{f1fc}", theme.name.clone(), Pick::Theme(theme.id.clone()));
        choice.row.on = on;
        choice
    };
    named("Theme", themes.all().iter().enumerate().map(theme).collect());
    // To group is a command.
    for setting in Setting::ALL.iter().filter(|one| one.path != setting::GROUP.path) {
        let about = setting.is_on(config).map_or(setting.title, |_| "Setting");
        named(about, setting.choices(config));
    }
    let section = |one: Section| Choice::new(one.icon(), one.title(), Pick::Settings(one));
    named("Settings", Section::ALL.map(section).into());
    choices
}

/// The choices that have every word of the text, best first.
pub fn find(choices: &[Choice], text: &str) -> Vec<usize> {
    let text = text.to_lowercase();
    let words = text.split_whitespace().collect::<Vec<_>>();
    let cost = |choice: &Choice| {
        let label = choice.row.label.to_lowercase();
        let about = choice.row.about.to_lowercase();
        let one = |word: &&str| {
            let starts = |text: &str| {
                text.split(|ch: char| !ch.is_alphanumeric()).any(|part| part.starts_with(word))
            };
            let ranks =
                [label.starts_with(word), starts(&label), starts(&about), label.contains(word)];
            ranks.iter().position(|fits| *fits)
        };
        words.iter().map(one).sum::<Option<usize>>()
    };
    let costs = choices.iter().enumerate().filter_map(|(at, choice)| Some((cost(choice)?, at)));
    let mut found = costs.collect::<Vec<_>>();
    found.sort();
    found.into_iter().map(|(_, at)| at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Palette;
    use navgator_core::{command::Keymap, theme};

    #[test]
    fn commands_are_found_by_any_of_their_words() {
        let ui = Ui::new(
            Palette::new(&theme::builtin()[0], false),
            navgator_core::config::Density::Normal,
            Keymap::default(),
        );
        let choices = commands(&Config::default(), &Themes::default(), &[], None, &ui);
        let first = |text: &str| {
            let found = find(&choices, text);
            found.first().map(|&at| choices[at].row.label.to_string())
        };
        assert_eq!(first("settings").as_deref(), Some("Settings"));
        assert_eq!(first("theme tokyo").as_deref(), Some("Tokyo Night"));
        assert_eq!(first("sort name").as_deref(), Some("Name"));
        assert_eq!(first("compa").as_deref(), Some("Compact"));
        // Each setting of the table, or a command for it.
        for setting in Setting::ALL {
            assert!(first(setting.title).is_some(), "{}", setting.path);
        }
        assert_eq!(first("nothing like it"), None);
        assert_eq!(find(&choices, "").len(), choices.len());
        let key = |command| {
            let title = Command::title(command);
            let choice = choices.iter().find(|choice| choice.row.label == title);
            choice.and_then(|choice| choice.row.key.clone()).map(|key| key.signs())
        };
        assert_eq!(key(Command::Themes).as_deref(), Some("⌘T"));
    }
}
