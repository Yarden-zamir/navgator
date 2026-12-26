//! Sections: how it looks, and how the list is ordered.

use super::{
    parts::{act, sign, title, Control, Part, Row},
    Page,
};
use crate::choice::{self, Choice, Pick};
use gpui::{Context, SharedString};
use navgator_core::{theme, world::Place};
use serde_json::{json, Value};

const SMALLEST: f32 = 8.;
const BIGGEST: f32 = 40.;

/// The values of a menu as a control: `name` is for the undo.
fn choices(name: &'static str, all: Vec<Choice>) -> Control {
    let on = all.iter().position(|choice| choice.row.on).unwrap_or(0);
    let all = all.into_iter().map(|choice| {
        let label = choice.row.label.clone();
        let what = format!("{name}: {label}");
        let set = act(move |page, _, cx| {
            if let Pick::Set(path, value) = &choice.pick {
                page.set(&what, path, value.clone(), cx);
            }
        });
        (label, set)
    });
    Control::Choice {
        all: all.collect(),
        on,
    }
}

pub(super) fn switch(name: &'static str, path: &'static str, on: bool) -> Control {
    Control::Switch {
        on,
        turn: act(move |page, _, cx| {
            let what = format!("{name}: {}", if on { "off" } else { "on" });
            page.set(&what, path, json!(!on), cx);
        }),
    }
}

/// `themes/reef.toml`
fn file(id: &str) -> String {
    format!("themes/{id}.toml")
}

impl Page {
    pub(super) fn look(&self) -> Vec<Part> {
        let look = &self.host.config().look;
        let now = self.theme_at();
        let mine = theme::find(&look.theme).is_none();
        let faint = theme::faint(&self.themes.all[now]);
        let about: SharedString = match faint.first() {
            Some((name, dark, contrast)) if mine => {
                let side = if *dark { "dark" } else { "light" };
                format!("Hard to read when {side}: {name} has a contrast of {contrast:.1}, and 4.5 is good.")
                    .into()
            }
            _ => self.themes.all[now].about.clone().into(),
        };
        let mut themes = Row::new("look.theme", self.themes.all[now].name.clone())
            .about(about)
            .words("theme colors copy new")
            .control(Control::Themes)
            .more("Copy as a new theme", |page, _, cx| page.copy_theme(cx));
        if mine {
            let id = look.theme.clone();
            themes = themes.more("Open its file", move |page, _, cx| {
                page.open_file(&file(&id), cx);
            });
        }
        if let Some(folder) = self.host.world().path(Place::Config, "themes") {
            if self.themes.all.len() + self.themes.broken.len() > theme::builtin().len() {
                themes = themes.more("Open the themes folder", move |page, _, cx| {
                    page.open_folder(folder.clone(), cx);
                });
            }
        }
        let mut parts = vec![title("Theme"), themes.into()];
        parts.extend(self.themes.broken.iter().map(|(id, problem)| {
            let name = file(id);
            let mut row = Row::new(format!("theme:{id}"), format!("{id}.toml"))
                .icon(sign("\u{f071}"))
                .words("theme broken")
                .control(Control::Button("Open the file".into()))
                .enter(move |page, _, cx| page.open_file(&name, cx));
            row.problem = Some(problem.clone());
            row.into()
        }));
        let size = look.size;
        let zoomed: SharedString = if (self.zoom - 1.).abs() > 0.01 {
            format!("The zoom makes it {:.0} % of this now", self.zoom * 100.).into()
        } else {
            "Everything grows with it".into()
        };
        let step = move |by: f32| {
            act(move |page, _, cx| {
                let size = (size + by).round().clamp(SMALLEST, BIGGEST);
                let what = format!("Text size: {size}");
                page.set(&what, "look.size", json!(size as i64), cx);
            })
        };
        parts.extend([
            title("Colors and sizes"),
            Row::new("look.mode", "Light or dark")
                .words("mode system")
                .control(choices("Light or dark", choice::modes(look.mode)))
                .into(),
            Row::new("look.density", "Row height")
                .about("Compact shows the most rows")
                .words("density space margin padding compact")
                .control(choices("Row height", choice::densities(look.density)))
                .into(),
            Row::new("look.size", "Text size")
                .about(zoomed)
                .words("font zoom bigger smaller")
                .control(Control::Step {
                    text: format!("{size}").into(),
                    less: step(-1.),
                    more: step(1.),
                })
                .into(),
        ]);
        parts
    }

    pub(super) fn list(&self) -> Vec<Part> {
        let list = self.host.config().list;
        vec![
            title("Order"),
            Row::new("list.sort", "Sort by")
                .words("order recent name")
                .control(choices("Sort by", choice::sorts(list.sort)))
                .into(),
            Row::new("list.group", "Group by folder")
                .about("Owner folders are the first level")
                .words("owner tree")
                .control(switch("Group by folder", "list.group", list.group))
                .into(),
            title("What is in it"),
            Row::new("list.sources", "Sources")
                .icon(sign(super::Section::Sources.icon()))
                .about("Where the items come from")
                .control(Control::Button("Show".into()))
                .enter(|page, window, cx| page.open(super::Section::Sources, window, cx))
                .into(),
            Row::new("list.rules", "Rules")
                .icon(sign(super::Section::Rules.icon()))
                .about("What to hide, move or mark")
                .control(Control::Button("Show".into()))
                .enter(|page, window, cx| page.open(super::Section::Rules, window, cx))
                .into(),
        ]
    }

    // -------------------------------------------------------------- themes

    /// The place of the theme that holds now.
    pub(super) fn theme_at(&self) -> usize {
        let config = self.host.config();
        let id = &config.look.theme;
        let all = &self.themes.all;
        all.iter()
            .position(|theme| theme.id.eq_ignore_ascii_case(id))
            .unwrap_or(0)
    }

    pub(super) fn use_theme(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(theme) = self.themes.all.get(at) else {
            return;
        };
        if at != self.theme_at() || theme.id != self.host.config().look.theme {
            let (what, id) = (format!("Theme: {}", theme.name), Value::from(&*theme.id));
            self.set(&what, "look.theme", id, cx);
        }
    }

    /// Write the theme as a file of the user, use it and open it.
    fn copy_theme(&mut self, cx: &mut Context<Self>) {
        let from = self.themes.all[self.theme_at()].clone();
        let taken = |id: &str| {
            let known = self.themes.all.iter().any(|theme| theme.id == id);
            known || self.themes.broken.iter().any(|(broken, _)| broken == id)
        };
        let id = theme::copy_id(&from.id, taken);
        let name = format!("{} copy", from.name);
        let written = theme::copy(&from, &id, &name)
            .and_then(|text| self.host.world().write(Place::Config, &file(&id), &text));
        if !self.finish(written) {
            return self.refresh(cx);
        }
        self.themes.all.push(theme::Theme {
            id: id.clone(),
            name: name.clone(),
            ..from
        });
        self.set(&format!("Theme: {name}"), "look.theme", json!(id), cx);
        self.open_file(&file(&id), cx);
    }
}
