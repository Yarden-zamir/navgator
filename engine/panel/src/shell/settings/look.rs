//! Sections: how it looks, and how the list is ordered.

use super::{
    parts::{act, show_folder, Control, Parts, Row},
    Page, Section,
};
use crate::{
    choice::{self, Choice, Pick},
    shell::form::words::count,
};
use gpui::{Context, SharedString};
use navgator_core::{theme, world::Place};
use serde_json::json;

const SMALLEST: f32 = 8.;
const BIGGEST: f32 = 40.;

/// What a menu for this setting has.
fn with_choices(row: Row, all: Vec<Choice>) -> Row {
    let on = all.iter().position(|choice| choice.row.on).unwrap_or(0);
    let values = all.into_iter().filter_map(|choice| match choice.pick {
        Pick::Set(_, value) => Some((choice.row.label, value)),
        _ => None,
    });
    row.choice(values.collect(), on)
}

/// `themes/reef.toml`
fn file(id: &str) -> String {
    format!("themes/{id}.toml")
}

impl Page {
    pub(super) fn look(&self, parts: &mut Parts) {
        let look = &self.host.config().look;
        let theme = &self.themes.all[self.theme_at()];
        let mine = theme::find(&look.theme).is_none();
        let faint = theme::faint(theme);
        let about = match faint.first() {
            Some((name, dark, contrast)) if mine => {
                let side = if *dark { "dark" } else { "light" };
                format!("Hard to read when {side}: {name} has a contrast of {contrast:.1}, and 4.5 is good.")
            }
            _ => theme.about.clone(),
        };
        let mut themes = Row::new("look.theme", theme.name.clone())
            .about(about)
            .words("theme colors copy new")
            .control(Control::Themes)
            .more("Copy as a new theme", act(Self::copy_theme));
        if mine {
            let name = file(&look.theme);
            themes = themes.more("Open its file", act(move |page, cx| page.open_file(&name, cx)));
        }
        let some = self.themes.all.len() + self.themes.broken.len() > theme::builtin().len();
        let folder = self.host.world().path(Place::Config, "themes");
        if let Some(folder) = folder.filter(|_| some) {
            themes = themes.more("Open the themes folder", show_folder(folder));
        }
        parts.title("Theme", "one TOML file each, yours in the folder themes beside the config");
        parts.row(Row { always: true, ..themes });
        for (id, problem) in &self.themes.broken {
            let name = file(id);
            let open = act(move |page, cx| page.open_file(&name, cx));
            let row = Row::new(format!("theme:{id}"), format!("{id}.toml"))
                .sign("\u{f071}")
                .words("theme broken")
                .button("Open the file", open);
            parts.row(Row { problem: Some(problem.clone()), ..row });
        }

        parts.title("Colors and sizes", "");
        let mode = Row::new("look.mode", "Light or dark")
            .about("Like the system follows the appearance of the window (NSAppearance)")
            .words("mode system");
        parts.row(with_choices(mode, choice::modes(look.mode)));
        let density = Row::new("look.density", "Row height")
            .about("Compact shows the most rows")
            .words("density space margin padding compact");
        parts.row(with_choices(density, choice::densities(look.density)));
        let size = look.size;
        let zoomed = match (self.zoom - 1.).abs() > 0.01 {
            true => format!("The zoom makes it {:.0} % of this now", self.zoom * 100.),
            false => "Everything grows with it, as all sizes are in rem".to_string(),
        };
        let step = |by: f32| {
            let size = (size + by).round().clamp(SMALLEST, BIGGEST);
            super::parts::set(format!("Text size: {size}"), "look.size".into(), json!(size as i64))
        };
        let text = SharedString::from(size.to_string());
        parts.row(
            Row::new("look.size", format!("Text size (points, {SMALLEST} to {BIGGEST})"))
                .about(zoomed)
                .words("font zoom bigger smaller")
                .control(Control::Step { text, less: step(-1.), more: step(1.) }),
        );
    }

    pub(super) fn list(&self, parts: &mut Parts) {
        let list = self.host.config().list;
        parts.title("Order", "");
        let sort = Row::new("list.sort", "Sort by")
            .about("Recent is the later one of opened here and changed")
            .words("order recent name");
        parts.row(with_choices(sort, choice::sorts(list.sort)));
        parts.row(
            Row::new("list.group", "Group by folder")
                .about("Owner folders, such as acorn/, are the first level (list.group)")
                .words("owner tree")
                .toggle(list.group),
        );
        parts.row(
            Row::new("list.split", "Own lines for what belongs to a worktree")
                .about("Its pull request, server and agent stand below it and not on its line (list.split)")
                .words("split nest join pull request server agent")
                .toggle(list.split),
        );
        parts.title("What is in it", "");
        parts.row(Row::link("list.sources", Section::Sources, "Where the items come from"));
        parts.row(Row::link("list.rules", Section::Rules, "What to hide, move or mark"));
        let views = self.host.config().views.len();
        parts.row(
            Row::in_the_file("views", "Views (searches with a name)", count(views, "view"))
                .about("[[views]] of the config has them, and view:name finds one"),
        );
    }

    // -------------------------------------------------------------- themes

    /// The place of the theme that holds now.
    pub(super) fn theme_at(&self) -> usize {
        let id = &self.host.config().look.theme;
        let mut all = self.themes.all.iter();
        all.position(|theme| theme.id.eq_ignore_ascii_case(id)).unwrap_or(0)
    }

    pub(super) fn next_theme(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(at) = self.theme_at().checked_add_signed(by) {
            self.use_theme(at, cx);
        }
    }

    pub(super) fn use_theme(&mut self, at: usize, cx: &mut Context<Self>) {
        let theme = self.themes.all.get(at);
        let other = theme.filter(|theme| theme.id != self.host.config().look.theme);
        if let Some(theme) = other {
            let (what, id) = (format!("Theme: {}", theme.name), json!(theme.id));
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
        if self.did(written, cx).is_none() {
            return;
        }
        self.themes.all.push(theme::Theme { id: id.clone(), name: name.clone(), ..from });
        self.set(&format!("Theme: {name}"), "look.theme", json!(id), cx);
        self.open_file(&file(&id), cx);
    }
}
