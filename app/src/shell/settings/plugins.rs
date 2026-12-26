//! Section: what each plugin brings, its settings and what is wrong with it.

use super::{
    editor::{plugin_id, Edit},
    fields::{plans, Plan, Shape},
    parts::{sign, title, Control, Part, Row},
    words::count,
    Page, SettingsEvent,
};
use gpui::{Context, Window};
use navgator_core::{
    plugin::Info,
    problem::Problem,
    starter::{self, FOLDER},
    user,
    world::Place,
};
use serde_json::{Map, Value};

impl Page {
    pub(super) fn plugins(&mut self) -> Vec<Part> {
        self.look_what_plugins_bring();
        let all = self.host.plugins().filter(|info| info.id != user::ID);
        let (yours, ours): (Vec<_>, Vec<_>) = all.partition(|info| info.folder.is_some());
        let mut parts = vec![title("Your plugins")];
        parts.extend(yours.into_iter().map(|info| self.plugin_row(info).into()));
        let mut new = Row::new("add:plugin", "New plugin")
            .icon(sign("\u{f067}"))
            .about("A folder with a manifest and a small program that works")
            .words("make write external program")
            .control(Control::Button("Make…".into()))
            .enter(|page, window, cx| {
                let plan = Plan::new("id", "Name", Shape::Text)
                    .hint("Letters, digits, - and _, such as ssh-fleet")
                    .required();
                page.edit(Edit::NewPlugin, vec![plan], Map::new(), window, cx);
            });
        let world = self.host.world();
        let some = world
            .list(Place::Config, FOLDER)
            .is_ok_and(|all| !all.is_empty());
        if some || self.host.plugins().any(|info| info.folder.is_some()) {
            if let Some(folder) = world.path(Place::Config, FOLDER) {
                new = new.more("Open the plugins folder", move |page, _, cx| {
                    page.open_folder(folder.clone(), cx);
                });
            }
        }
        parts.push(new.into());
        parts.push(title("Built in"));
        parts.extend(ours.into_iter().map(|info| self.plugin_row(info).into()));
        parts
    }

    fn plugin_row(&self, info: Info) -> Row {
        let config = self.host.config();
        let brings = self.brings.get(&info.id).cloned().unwrap_or_default();
        let sources = config.sources.iter();
        let sources = sources.filter(|source| source.plugin == info.id).count();
        let mut has = Vec::new();
        match sources {
            0 if info.source.is_some() => has.push("no source yet".to_string()),
            0 => {}
            some => has.push(count(some, "source")),
        }
        for (some, word) in [
            (brings.previews.len(), "preview"),
            (brings.actions.len(), "action"),
        ] {
            if some > 0 {
                has.push(count(some, word));
            }
        }
        let names = brings.actions.values().cloned().collect::<Vec<_>>();
        let words = format!("plugin {} {}", info.id, names.join(" "));
        let mut row = Row::new(format!("plugin:{}", info.id), info.name.clone())
            .icon(info.icon.clone().or_else(|| sign("\u{f1e6}")))
            .about(info.about.clone())
            .value(has.join(" · "))
            .words(words);
        if let Some(schema) = &info.settings {
            let (id, plans) = (info.id.clone(), plans(schema));
            row = row
                .control(Control::Button("Change".into()))
                .enter(move |page, window, cx| {
                    let config = page.host.config();
                    let old = config.plugins.get(&id).and_then(Value::as_object);
                    let old = old.cloned().unwrap_or_default();
                    page.edit(Edit::Plugin(id.clone()), plans.clone(), old, window, cx);
                });
        }
        if let Some(folder) = info.folder.clone() {
            let open = folder.clone();
            row = row.more("Open its folder", move |page, _, cx| {
                page.open_folder(open.clone(), cx);
            });
            if row.enter.is_none() {
                row = row.enter(move |page, _, cx| page.open_folder(folder.clone(), cx));
            }
        }
        if sources == 0 && info.source.is_some() && info.problem.is_none() {
            let id = info.id.clone();
            row = row.more("Add a source", move |page, window, cx| {
                page.open(super::Section::Sources, window, cx);
                page.select(&format!("add:{id}"), cx);
                page.edit_source(None, &id, window, cx);
            });
        }
        row.problem = info.problem;
        row
    }

    /// The names of all that a plugin brings, for the open form.
    pub(super) fn brought(&self, id: &str) -> Vec<(&'static str, String)> {
        let Some(brings) = self.brings.get(id) else {
            return Vec::new();
        };
        let previews = brings.previews.values().filter(|name| !name.is_empty());
        [
            ("Previews", previews.cloned().collect::<Vec<_>>()),
            ("Actions", brings.actions.values().cloned().collect()),
            ("Creates", brings.creators.values().cloned().collect()),
        ]
        .into_iter()
        .filter(|(_, all)| !all.is_empty())
        .map(|(name, all)| (name, all.join(", ")))
        .collect()
    }

    pub(super) fn save_plugin(&self, id: &str, values: Map<String, Value>) -> Result<(), Problem> {
        self.edits.change(&format!("Settings of {id}"), |all| {
            let plugins = all
                .entry("plugins")
                .or_insert_with(|| Value::Object(Map::new()));
            let Some(plugins) = plugins.as_object_mut() else {
                return;
            };
            if values.is_empty() {
                plugins.remove(id);
            } else {
                plugins.insert(id.to_string(), Value::Object(values));
            }
        })
    }

    pub(super) fn make_plugin(
        &mut self,
        values: &Map<String, Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let world = self.host.world().clone();
        match starter::create(world.as_ref(), &plugin_id(values)) {
            Ok(folder) => {
                self.leave_editor(cx);
                self.finish(Ok(()));
                if let Some(path) = world.path(Place::Config, &folder) {
                    self.open_folder(path, cx);
                }
                // The plugins folder is watched, so its row comes by itself.
                cx.emit(SettingsEvent::Say("The plugin is ready to change".into()));
                self.refresh(cx);
            }
            Err(problem) => {
                if let Some(editor) = &mut self.editor {
                    editor.problem = Some(problem);
                }
            }
        }
        self.focus(window, cx);
    }
}
