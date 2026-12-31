//! Pictures of a theme in every size and density, to look at.

use crate::{demo, steps::settings, Ui};
use gpui::{px, size, Modifiers};

/// `NAVGATOR_MODE` names light or dark, so that two processes can share the
/// work.
pub fn draw(theme: &str) {
    let only = std::env::var("NAVGATOR_MODE").ok();
    let modes = ["light", "dark"].into_iter();
    for mode in modes.filter(|mode| only.as_ref().is_none_or(|only| only == mode)) {
        for (width, height) in [(1280., 800.), (1728., 1080.), (3440., 1400.)] {
            for density in ["compact", "normal", "roomy"] {
                // `NAVGATOR_SIZE=20` is for the text.
                let text = std::env::var("NAVGATOR_SIZE").unwrap_or_else(|_| "14".to_string());
                let look = format!(
                    "[look]\nsize = {text}\ntheme = \"{theme}\"\nmode = \"{mode}\"\ndensity = \"{density}\"\n{}",
                    demo::CONFIG
                );
                // `NAVGATOR_SETTINGS=dark-compact` draws only the settings, and
                // only like this.
                let only = std::env::var("NAVGATOR_SETTINGS").ok();
                let kind = format!("{mode}-{density}");
                if width == 1280. && only.as_ref().is_none_or(|only| kind.contains(only)) {
                    settings::pictures(&look, &format!("{theme}-{kind}"));
                }
                if only.is_some() {
                    continue;
                }
                let mut ui = Ui::open(&look, size(px(width), px(height)));
                let name = |what: &str| format!("{theme}-{mode}-{width}-{density}-{what}");
                ui.keys("right down");
                ui.picture(&name("list"));
                // One size is enough for what does not depend on it.
                if width != 1280. || density != "normal" {
                    continue;
                }
                ui.keys("tab");
                ui.picture(&name("preview"));
                ui.keys("escape");
                ui.text("lan #m");
                ui.picture(&name("search"));
                ui.fresh();
                ui.keys("cmd-k");
                ui.picture(&name("actions"));
                ui.fresh();
                ui.keys("cmd-n");
                ui.picture(&name("create"));
                ui.fresh();
                ui.keys("f2");
                ui.picture(&name("inline-rename"));
                ui.keys("escape ctrl-t");
                ui.picture(&name("inline-tags"));
                ui.fresh();
                ui.keys("cmd-k");
                ui.text("add");
                ui.keys("enter");
                ui.picture(&name("action-editor"));
                ui.fresh();
                ui.hold(Modifiers::command());
                ui.settle();
                ui.picture(&name("held"));
                ui.hold(Modifiers::default());
                ui.keys("cmd-t");
                ui.picture(&name("themes"));
                ui.fresh();
                ui.with(|shell, window, cx| shell.start_named(&"fail".into(), window, cx));
                ui.settle();
                ui.picture(&name("problem"));
                ui.fresh();
                ui.text(">the");
                ui.picture(&name("commands"));
            }
        }
    }
}
