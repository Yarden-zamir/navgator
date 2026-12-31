//! Section: what each plugin brings, its settings and what is wrong with it.

use super::{
    editor::Edit,
    parts::{edit, show_folder, Group, Parts, Row},
    Page, Section,
};
use crate::shell::form::words::count;
use gpui::{Context, Window};
use navgator_core::{plugin::Info, starter::FOLDER, user, world::Place};
use std::rc::Rc;

impl Page {
    pub(super) fn plugins(&mut self, parts: &mut Parts) {
        self.look_what_plugins_bring();
        let all = self.host.plugins().filter(|info| info.id != user::ID);
        let (yours, ours): (Vec<_>, Vec<_>) = all.partition(|info| info.folder.is_some());
        let mut new = Row::new("add:plugin", "New plugin")
            .sign("\u{f067}")
            .about("A folder with a manifest and a small program that works")
            .words("make write external program")
            .button("Make…", edit(Edit::NewPlugin));
        let world = self.host.world();
        let some =
            !yours.is_empty() || world.list(Place::Config, FOLDER).is_ok_and(|all| !all.is_empty());
        if let Some(folder) = world.path(Place::Config, FOLDER).filter(|_| some) {
            new = new.more("Open the plugins folder", show_folder(folder));
        }
        parts.title("Your plugins", "");
        yours.into_iter().for_each(|info| parts.row(self.plugin_row(info)));
        parts.row(new);
        let ours = ours.into_iter().map(|info| self.plugin_row(info)).collect::<Vec<_>>();
        let group = Group {
            key: "fold:plugins",
            title: "Built in",
            note: "",
            holds: count(ours.len(), "plugin"),
            open: true,
        };
        parts.fold(group, ours);
    }

    fn plugin_row(&self, info: Info) -> Row {
        let config = self.host.config();
        let brings = self.brings().get(&info.id).cloned().unwrap_or_default();
        let sources = config.sources.iter().filter(|source| source.plugin == info.id).count();
        let has = [
            (sources, "source"),
            (brings.previews.len(), "preview"),
            (brings.actions.len(), "action"),
        ];
        let has = has.into_iter().filter(|(some, _)| *some > 0);
        let mut has = has.map(|(some, word)| count(some, word)).collect::<Vec<_>>();
        let lacks_source = sources == 0 && info.source.is_some();
        if lacks_source {
            has.insert(0, "no source yet".to_string());
        }
        let names = brings.actions.into_values().collect::<Vec<_>>();
        let mut row = Row::new(format!("plugin:{}", info.id), info.name)
            .sign("\u{f1e6}")
            .icon(info.icon)
            .about(info.about)
            .value(has.join(" · "))
            .words(format!("plugin {} {}", info.id, names.join(" ")));
        if let Some(folder) = info.folder {
            let open = show_folder(folder);
            row = row.more("Open its folder", open.clone()).enter(open);
        }
        if info.settings.is_some() {
            row = row.button("Change", edit(Edit::Plugin(info.id.clone())));
        }
        let off = config.off.contains(&info.id);
        let id = info.id.clone();
        let turn = Rc::new(move |page: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
            let what = format!("{id}: {}", if off { "on" } else { "off" });
            let result = page.edits.adjust(&what, "off", |config| {
                let mut all = config.off.clone();
                all.retain(|have| *have != id);
                if !off {
                    all.push(id.clone());
                }
                Ok(serde_json::json!(all))
            });
            page.did(result, cx);
        });
        if off {
            row = row.value("off".to_string());
        }
        row = match off {
            true => row.button("Turn on", turn),
            false => row.more("Turn off", turn),
        };
        if lacks_source && info.problem.is_none() {
            let id = info.id;
            let add =
                Rc::new(move |page: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    page.open(Section::Sources, window, cx);
                    page.select(&format!("add:{id}"), cx);
                    page.edit(Edit::source(&id), window, cx);
                });
            row = row.more("Add a source", add);
        }
        Row { problem: info.problem, ..row }
    }

    /// The names of all that a plugin brings, for the open form.
    pub(super) fn brought(&self, edit: &Edit) -> Vec<(&'static str, String)> {
        let Edit::Plugin(id) = edit else { return Vec::new() };
        let brings = self.brings();
        let Some(brings) = brings.get(id) else { return Vec::new() };
        let names = [
            ("Previews", &brings.previews),
            ("Actions", &brings.actions),
            ("Creates", &brings.creators),
        ];
        let names = names.map(|(what, all)| {
            let all = all.values().filter(|name| !name.is_empty()).cloned();
            (what, all.collect::<Vec<_>>().join(", "))
        });
        names.into_iter().filter(|(_, all)| !all.is_empty()).collect()
    }
}
