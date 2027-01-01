//! The settings that are a switch or one of a few values. The settings page, the
//! menus and the `>` search read what they are called and what they can be from
//! here. A setting with a control of its own, such as a key, is only on the page.

// spec: docs/specs/settings.md

use crate::choice::{Choice, Pick};
use navgator_core::{
    config::{Config, Sort},
    item::Icon,
};
use serde_json::{json, Value};

pub struct Setting {
    /// Its place in the config, such as `look.mode`.
    pub path: &'static str,
    pub title: &'static str,
    pub about: &'static str,
    /// More words that find it.
    pub words: &'static str,
    now: fn(&Config) -> Value,
    values: Values,
}

enum Values {
    /// With its sign for a menu.
    Switch(&'static str),
    /// Each as the config says it, with its sign and its name.
    Few(&'static [(&'static str, &'static str, &'static str)]),
}

pub const MODE: Setting = Setting {
    path: "look.mode",
    title: "Light or dark",
    about: "Like the system follows the appearance of the window (NSAppearance)",
    words: "mode system",
    now: |config| json!(config.look.mode),
    values: Values::Few(&[
        ("auto", "\u{f042}", "Like the system"),
        ("light", "\u{f185}", "Light"),
        ("dark", "\u{f186}", "Dark"),
    ]),
};

pub const DENSITY: Setting = Setting {
    path: "look.density",
    title: "Row height",
    about: "Compact shows the most rows",
    words: "density space margin padding compact",
    now: |config| json!(config.look.density),
    values: Values::Few(&[
        ("compact", "\u{f0c9}", "Compact"),
        ("normal", "\u{f0c9}", "Normal"),
        ("roomy", "\u{f0c9}", "Roomy"),
    ]),
};

pub const SORT: Setting = Setting {
    path: "list.sort",
    title: "Sort by",
    about: "Recent is the later one of opened here and changed",
    words: "order recent name",
    now: |config| json!(config.list.sort),
    values: Values::Few(&[
        ("recent", "\u{f017}", "Recent"),
        ("opened", "\u{f08e}", "Opened here"),
        ("changed", "\u{f044}", "Changed"),
        ("created", "\u{f271}", "Created"),
        ("name", "\u{f15d}", "Name"),
    ]),
};

pub fn sort_icon(sort: Sort) -> Option<Icon> {
    let Values::Few(all) = SORT.values else { return None };
    let sort = json!(sort);
    let (_, sign, _) = all.iter().find(|(one, ..)| sort == *one)?;
    Icon::glyph(sign)
}

pub const GROUP: Setting = Setting {
    path: "list.group",
    title: "Group by folder",
    about: "Owner folders, such as acorn/, are the first level (list.group)",
    words: "owner tree",
    now: |config| json!(config.list.group),
    values: Values::Switch(""),
};

pub const SPLIT: Setting = Setting {
    path: "list.split",
    title: "Own lines for what belongs to an item",
    about: "It stands below the item and not as a sign on its line (list.split)",
    words: "split nest join line below",
    now: |config| json!(config.list.split),
    values: Values::Switch(""),
};

pub const HIDE: Setting = Setting {
    path: "app.hide_on_blur",
    title: "Hide when another window takes the keyboard",
    about: "The panel is not the key window any more (app.hide_on_blur)",
    words: "blur focus",
    now: |config| json!(config.app.hide_on_blur),
    values: Values::Switch("\u{f2d1}"),
};

pub const REMEMBER: Setting = Setting {
    path: "preview.remember",
    title: "Come back to the same tab",
    about: "For how long an item shows the preview that you chose last",
    words: "remember preview tab time",
    now: |config| json!(config.preview.remember),
    values: Values::Few(&[
        ("off", "", "Never"),
        ("1h", "", "An hour"),
        ("1d", "", "A day"),
        ("7d", "", "A week"),
    ]),
};

impl Setting {
    pub const ALL: [Self; 7] = [MODE, DENSITY, SORT, GROUP, SPLIT, REMEMBER, HIDE];

    /// `Some` for a switch.
    pub fn is_on(&self, config: &Config) -> Option<bool> {
        matches!(self.values, Values::Switch(_)).then(|| (self.now)(config) == true)
    }

    /// Each value to pick from, or the other side of a switch.
    pub fn choices(&self, config: &Config) -> Vec<Choice> {
        let now = (self.now)(config);
        let choice = |sign, name: &str, value: Value, does: &str, on| {
            let what = format!("{}: {does}", self.title);
            let mut choice =
                Choice::new(sign, name.to_string(), Pick::Set { path: self.path, value, what });
            choice.row.on = on;
            choice
        };
        let all = match self.values {
            Values::Switch(sign) => {
                let on = now == true;
                let does = if on { "off" } else { "on" };
                return vec![choice(sign, self.title, json!(!on), does, on)];
            }
            Values::Few(all) => all,
        };
        let few =
            all.iter().map(|(one, sign, name)| choice(sign, name, json!(one), name, now == *one));
        let mut few = few.collect::<Vec<_>>();
        // Another value of the config has a place of its own.
        if let (false, Some(name)) = (few.iter().any(|one| one.row.on), now.as_str()) {
            few.push(choice("", name, now.clone(), name, true));
        }
        few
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
