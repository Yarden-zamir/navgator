//! Pictures of a theme in every size and density, to look at. `NAVGATOR_MODE`
//! names light or dark, so that two processes can share the work.

use crate::{
    walks,
    world::{Kind, CONFIG},
    Ui,
};
use gpui::{px, size};

pub fn draw(theme: &str) {
    let only = std::env::var("NAVGATOR_MODE").ok();
    // `NAVGATOR_SIZE=20` is for the text.
    let text = std::env::var("NAVGATOR_SIZE").unwrap_or_else(|_| "14".to_string());
    for mode in ["light", "dark"] {
        if only.as_ref().is_some_and(|only| only != mode) {
            continue;
        }
        for (wide, high) in [(1280., 800.), (1728., 1080.), (3440., 1400.)] {
            for density in ["compact", "normal", "roomy"] {
                let look = format!("[look]\nsize = {text}\ntheme = \"{theme}\"\nmode = \"{mode}\"\ndensity = \"{density}\"\n");
                if wide == 1280. {
                    walks::pictures(&look, &format!("{theme}-{mode}-{density}"));
                }
                let (config, page) = (format!("{look}{CONFIG}"), size(px(wide), px(high)));
                let mut ui = Ui::open(Kind::Demo, &config, page);
                let mut draw = |keys: &str, what: &str| {
                    ui.keys(&format!("{keys} shot:{theme}-{mode}-{wide}-{density}-{what}"));
                };
                draw("right down", "list");
                // One size is enough for what does not depend on it.
                if wide != 1280. || density != "normal" {
                    continue;
                }
                for (keys, what) in [
                    ("tab", "preview"),
                    ("escape 'lan #m'", "search"),
                    ("fresh: cmd-k", "actions"),
                    ("fresh: cmd-n", "create"),
                    ("fresh: f2", "inline-rename"),
                    ("escape ctrl-t", "inline-tags"),
                    ("fresh: cmd-k 'add' enter", "action-editor"),
                    ("fresh: hold:cmd", "held"),
                    ("hold: cmd-t", "themes"),
                    ("fresh: start:fail", "problem"),
                    ("fresh: '>the'", "commands"),
                ] {
                    draw(keys, what);
                }
            }
        }
    }
}
