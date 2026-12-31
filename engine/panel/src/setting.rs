//! The settings that are a switch or one of a few values. The settings page, the
//! menus and the `>` search read what they are called and what they can be from
//! here. A setting with a control of its own, such as a key, is only on the page.

// spec: docs/specs/settings.md

use crate::choice::{Choice, Pick};
use navgator_core::{
    config::{Config, Density, Mode, Sort},
    item::Icon,
};
use serde::Serialize;
use serde_json::{json, Value};

pub struct Setting {
    /// Its place in the config, such as `look.mode`.
    pub path: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    /// More words that find it.
    pub words: &'static str,
    values: Values,
}

enum Values {
    /// With its sign for a menu.
    Switch(&'static str, fn(&Config) -> bool),
    Few(fn(&Config) -> Vec<One>),
}

struct One {
    sign: &'static str,
    name: String,
    value: Value,
    on: bool,
}

/// A value of the config with its sign and its name.
type Named<T> = (T, &'static str, &'static str);

fn few<T: Copy + PartialEq + Serialize>(all: &[Named<T>], now: T) -> Vec<One> {
    let one = |&(one, sign, name): &Named<T>| One {
        sign,
        name: name.to_string(),
        value: json!(one),
        on: one == now,
    };
    all.iter().map(one).collect()
}

pub const MODE: Setting = Setting {
    path: "look.mode",
    title: "Light or dark",
    about: "Like the system follows the appearance of the window (NSAppearance)",
    words: "mode system",
    values: Values::Few(|config| {
        let all = [
            (Mode::Auto, "\u{f042}", "Like the system"),
            (Mode::Light, "\u{f185}", "Light"),
            (Mode::Dark, "\u{f186}", "Dark"),
        ];
        few(&all, config.look.mode)
    }),
};

pub const DENSITY: Setting = Setting {
    path: "look.density",
    title: "Row height",
    about: "Compact shows the most rows",
    words: "density space margin padding compact",
    values: Values::Few(|config| {
        let all = [
            (Density::Compact, "\u{f0c9}", "Compact"),
            (Density::Normal, "\u{f0c9}", "Normal"),
            (Density::Roomy, "\u{f0c9}", "Roomy"),
        ];
        few(&all, config.look.density)
    }),
};

const SORTS: [Named<Sort>; 5] = [
    (Sort::Recent, "\u{f017}", "Recent"),
    (Sort::Opened, "\u{f08e}", "Opened here"),
    (Sort::Changed, "\u{f044}", "Changed"),
    (Sort::Created, "\u{f271}", "Created"),
    (Sort::Name, "\u{f15d}", "Name"),
];

pub const SORT: Setting = Setting {
    path: "list.sort",
    title: "Sort by",
    about: "Recent is the later one of opened here and changed",
    words: "order recent name",
    values: Values::Few(|config| few(&SORTS, config.list.sort)),
};

pub fn sort_icon(sort: Sort) -> Option<Icon> {
    let (_, sign, _) = SORTS.iter().find(|(one, ..)| *one == sort)?;
    Icon::glyph(sign)
}

pub const GROUP: Setting = Setting {
    path: "list.group",
    title: "Group by folder",
    about: "Owner folders, such as acorn/, are the first level (list.group)",
    words: "owner tree",
    values: Values::Switch("", |config| config.list.group),
};

pub const SPLIT: Setting = Setting {
    path: "list.split",
    title: "Own lines for what belongs to an item",
    about: "It stands below the item and not as a sign on its line (list.split)",
    words: "split nest join line below",
    values: Values::Switch("", |config| config.list.split),
};

pub const HIDE: Setting = Setting {
    path: "app.hide_on_blur",
    title: "Hide when another window takes the keyboard",
    about: "The panel is not the key window any more (app.hide_on_blur)",
    words: "blur focus",
    values: Values::Switch("\u{f2d1}", |config| config.app.hide_on_blur),
};

pub const REMEMBER: Setting = Setting {
    path: "preview.remember",
    title: "Come back to the same tab",
    about: "For how long an item shows the preview that you chose last",
    words: "remember preview tab time",
    values: Values::Few(|config| {
        let now = config.preview.remember.as_str();
        let all = [
            ("off", "", "Never"),
            ("1h", "", "An hour"),
            ("1d", "", "A day"),
            ("7d", "", "A week"),
        ];
        let mut few = few(&all, now);
        if few.iter().all(|one| !one.on) {
            // Another time of the config has a place of its own.
            few.push(One { sign: "", name: now.to_string(), value: json!(now), on: true });
        }
        few
    }),
};

impl Setting {
    pub const ALL: [Self; 7] = [MODE, DENSITY, SORT, GROUP, SPLIT, REMEMBER, HIDE];

    /// `Some` for a switch.
    pub fn is_on(&self, config: &Config) -> Option<bool> {
        match self.values {
            Values::Switch(_, is_on) => Some(is_on(config)),
            Values::Few(_) => None,
        }
    }

    /// Each value to pick from, or the other side of a switch.
    pub fn choices(&self, config: &Config) -> Vec<Choice> {
        match self.values {
            Values::Switch(sign, is_on) => {
                let on = is_on(config);
                let does = format!("{}: {}", self.title, if on { "off" } else { "on" });
                vec![self.choice(sign, self.title, does, json!(!on), on)]
            }
            Values::Few(all) => {
                let choice = |one: One| {
                    let does = format!("{}: {}", self.title, one.name);
                    self.choice(one.sign, &one.name, does, one.value, one.on)
                };
                all(config).into_iter().map(choice).collect()
            }
        }
    }

    fn choice(&self, sign: &str, name: &str, does: String, value: Value, on: bool) -> Choice {
        let pick = Pick::Set { path: self.path, value, what: does };
        let mut choice = Choice::new(sign, name.to_string(), pick);
        choice.row.on = on;
        choice
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{config::change::with_value, product::Product};

    // spec: docs/specs/settings.md#8
    #[test]
    fn each_value_is_one_that_the_config_takes() {
        for setting in Setting::ALL {
            let all = setting.choices(&Config::default());
            for (at, choice) in all.iter().enumerate() {
                let Pick::Set { path, value, .. } = &choice.pick else { panic!("no value") };
                let text = with_value("", path, value, &Product::BARE).expect("a known key");
                let config = Config::parse(&text, &Product::BARE).expect("a known value");
                match setting.is_on(&config) {
                    Some(on) => assert_eq!(json!(on), *value, "{path}"),
                    None => {
                        let on = setting.choices(&config).iter().position(|one| one.row.on);
                        assert_eq!(on, Some(at), "{path}");
                    }
                }
            }
        }
    }
}
