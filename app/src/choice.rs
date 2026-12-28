//! One thing to pick from a menu or from the `>` search.

use crate::{
    components::MenuRow,
    preview::rows::To,
    shell::{PaneId, Section},
    ui::{Does, Ui},
};
use gpui::SharedString;
use navgator_core::{
    command::{Command, Where},
    config::{Config, Density, Mode, Sort},
    item::{Icon, Item, ItemId},
    plugin::{Action, Effect},
    theme::Theme,
};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    Does(Does),
    /// Run an action for this item, whatever is selected by now.
    Run(Arc<Action>, Option<Arc<Item>>),
    /// Set one value of the config, such as `look.theme`.
    Set(&'static str, Value),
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
    /// An action, by its plugin and id, for every selected item.
    Many(String, String),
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

#[derive(Clone, Debug)]
pub struct Choice {
    pub row: MenuRow,
    pub pick: Pick,
}

pub fn sign(glyph: &str) -> Option<Icon> {
    Some(Icon::Glyph(glyph.to_string()))
}

impl Choice {
    fn set(icon: &str, label: &str, key: &'static str, value: Value, on: bool) -> Self {
        Self {
            row: MenuRow {
                icon: sign(icon),
                label: label.to_string().into(),
                on,
                ..MenuRow::default()
            },
            pick: Pick::Set(key, value),
        }
    }

    /// For the `>` search, where a value stands without the name of its menu.
    fn about(mut self, about: &'static str) -> Self {
        self.row.about = about.into();
        self
    }

    pub fn command(command: Command, ui: &Ui) -> Self {
        let does = Does::from(command);
        Self {
            row: MenuRow {
                icon: does.icon(),
                label: does.title(),
                key: ui.key(&does),
                ..MenuRow::default()
            },
            pick: Pick::Does(does),
        }
    }

    /// The same one in a newer list.
    pub fn id(&self) -> SharedString {
        match &self.pick {
            Pick::Does(does) => does.id(),
            Pick::Run(action, _) => format!("{}/{}", action.plugin, action.id).into(),
            Pick::Set(key, value) => format!("{key}={value}").into(),
            _ => self.row.label.clone(),
        }
    }

    pub fn action(action: Action, item: Option<Arc<Item>>, ui: &Ui) -> Self {
        let action = Arc::new(action);
        let does = Does::Action(Arc::clone(&action), item.clone());
        Self {
            row: MenuRow {
                icon: does.icon(),
                label: does.title(),
                key: ui.key(&does),
                ..MenuRow::default()
            },
            pick: Pick::Run(action, item),
        }
    }
}

pub fn sorts(now: Sort) -> Vec<Choice> {
    [
        (Sort::Recent, "\u{f017}", "Recent", "recent"),
        (Sort::Opened, "\u{f08e}", "Opened here", "opened"),
        (Sort::Changed, "\u{f044}", "Changed", "changed"),
        (Sort::Created, "\u{f271}", "Created", "created"),
        (Sort::Name, "\u{f15d}", "Name", "name"),
    ]
    .into_iter()
    .map(|(sort, icon, label, id)| {
        let value = Value::from(id);
        Choice::set(icon, label, "list.sort", value, sort == now)
    })
    .collect()
}

pub fn sort_icon(sort: Sort) -> Option<Icon> {
    sorts(sort)
        .into_iter()
        .find(|choice| choice.row.on)
        .and_then(|choice| choice.row.icon)
}

pub fn densities(now: Density) -> Vec<Choice> {
    [
        (Density::Compact, "Compact", "compact"),
        (Density::Normal, "Normal", "normal"),
        (Density::Roomy, "Roomy", "roomy"),
    ]
    .into_iter()
    .map(|(density, label, id)| {
        let value = Value::from(id);
        Choice::set("\u{f0c9}", label, "look.density", value, density == now)
    })
    .collect()
}

pub fn modes(now: Mode) -> Vec<Choice> {
    [
        (Mode::Auto, "\u{f042}", "Like the system", "auto"),
        (Mode::Light, "\u{f185}", "Light", "light"),
        (Mode::Dark, "\u{f186}", "Dark", "dark"),
    ]
    .into_iter()
    .map(|(mode, icon, label, id)| {
        let value = Value::from(id);
        Choice::set(icon, label, "look.mode", value, mode == now)
    })
    .collect()
}

fn themes(all: &[Theme], now: &str) -> Vec<Choice> {
    all.iter()
        .map(|theme| {
            let value = Value::from(theme.id.as_str());
            Choice::set(
                "\u{f1fc}",
                &theme.name,
                "look.theme",
                value,
                theme.id == now,
            )
        })
        .collect()
}

/// Everything that `>` finds: what the app can do, what can be done with the
/// selected item, and the values of the settings.
pub fn commands(
    config: &Config,
    all: &[Theme],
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
        .map(|&command| Choice::command(command, ui))
        .collect::<Vec<_>>();
    if let Some(item) = item {
        choices.extend(actions.iter().map(|action| {
            let mut choice = Choice::action(action.clone(), Some(Arc::clone(&item)), ui);
            choice.row.about = item.name.clone().into();
            choice
        }));
    }
    let named = |choices: Vec<Choice>, about: &'static str| {
        choices.into_iter().map(move |choice| choice.about(about))
    };
    choices.extend(named(themes(all, &config.look.theme), "Theme"));
    choices.extend(named(modes(config.look.mode), "Light or dark"));
    choices.extend(named(densities(config.look.density), "Row height"));
    choices.extend(named(sorts(config.list.sort), "Sort by"));
    choices.extend(Section::ALL.map(|section| Choice {
        row: MenuRow {
            icon: sign(section.icon()),
            label: section.title().into(),
            about: "Settings".into(),
            ..MenuRow::default()
        },
        pick: Pick::Settings(section),
    }));
    let blur = config.app.hide_on_blur;
    choices.push(
        Choice::set(
            "\u{f2d1}",
            "Hide when another window takes the keyboard",
            "app.hide_on_blur",
            Value::Bool(!blur),
            blur,
        )
        .about("Setting"),
    );
    choices
}

/// The choices that have every word of the text, best first.
pub fn find(choices: &[Choice], text: &str) -> Vec<usize> {
    let text = text.to_lowercase();
    let words = text.split_whitespace().collect::<Vec<_>>();
    let mut found = choices
        .iter()
        .enumerate()
        .filter_map(|(index, choice)| {
            let label = choice.row.label.to_lowercase();
            let about = choice.row.about.to_lowercase();
            let mut cost = 0;
            for word in &words {
                let starts = |text: &str| {
                    text.split(|ch: char| !ch.is_alphanumeric())
                        .any(|part| part.starts_with(word))
                };
                cost += if label.starts_with(word) {
                    0
                } else if starts(&label) {
                    1
                } else if starts(&about) {
                    2
                } else if label.contains(word) {
                    3
                } else {
                    return None;
                };
            }
            Some((cost, index))
        })
        .collect::<Vec<_>>();
    found.sort();
    found.into_iter().map(|(_, index)| index).collect()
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
            Density::Normal,
            Keymap::default(),
        );
        let choices = commands(&Config::default(), &theme::builtin(), &[], None, &ui);
        let first = |text: &str| {
            let found = find(&choices, text);
            found.first().map(|&at| choices[at].row.label.to_string())
        };
        assert_eq!(first("settings").as_deref(), Some("Settings"));
        assert_eq!(first("theme tokyo").as_deref(), Some("Tokyo Night"));
        assert_eq!(first("sort name").as_deref(), Some("Name"));
        assert_eq!(first("compa").as_deref(), Some("Compact"));
        assert_eq!(first("nothing like it"), None);
        assert_eq!(find(&choices, "").len(), choices.len());
        let key = |command| {
            let title = Command::title(command);
            let choice = choices.iter().find(|choice| choice.row.label == title);
            choice
                .and_then(|choice| choice.row.key.clone())
                .map(|key| key.signs())
        };
        assert_eq!(key(Command::Themes).as_deref(), Some("⌘T"));
    }

    #[test]
    fn each_sort_mode_has_its_icon() {
        let icons = sorts(Sort::Recent)
            .into_iter()
            .map(|choice| format!("{:?}", choice.row.icon))
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(icons.len(), 5);
    }
}
