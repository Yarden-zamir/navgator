//! Pictures of a theme in every size and density, to look at.

use crate::{demo, steps::settings, Ui};
use gpui::{px, size, Modifiers};

pub fn draw(theme: &str) {
    for mode in ["light", "dark"] {
        for (width, height) in [(1280., 800.), (1728., 1080.), (3440., 1400.)] {
            for density in ["compact", "normal", "roomy"] {
                let look = format!(
                    "[look]\ntheme = \"{theme}\"\nmode = \"{mode}\"\ndensity = \"{density}\"\n{}",
                    demo::CONFIG
                );
                if width == 1280. {
                    settings::pictures(&look, &format!("{theme}-{mode}-{density}"));
                }
                // Only the settings, to look at them again and again.
                if std::env::var_os("NAVGATOR_SETTINGS").is_some() {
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
                ui.keys("cmd-n enter tab");
                ui.picture(&name("form"));
                ui.fresh();
                ui.hold(Modifiers::command());
                ui.settle();
                ui.picture(&name("held"));
                ui.hold(Modifiers::default());
                ui.keys("cmd-t");
                ui.picture(&name("themes"));
                ui.fresh();
                ui.with(|shell, window, cx| shell.start_named("fail", window, cx));
                ui.settle();
                ui.picture(&name("problem"));
                ui.fresh();
                ui.text(">the");
                ui.picture(&name("commands"));
            }
        }
    }
}
