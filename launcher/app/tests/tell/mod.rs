//! What the user sees and what came of it, one word at a time.

use crate::Ui;
use gpui::Entity;
use navgator_core::{
    command::Command, config::FILE, item::ItemId, list::Row, plugin::Effect, world::Place,
};
use navgator_demo::id;
use navgator_panel::{
    list::Line,
    platform,
    shell::{
        settings::{Control, Editor, Row as Setting},
        Form, Overlay, Page,
    },
    ui::Ui as Look,
};
use std::mem::take;

fn yes(is: bool) -> String {
    if is { "yes" } else { "no" }.to_string()
}

fn all(words: impl IntoIterator<Item = impl ToString>) -> String {
    words.into_iter().map(|word| word.to_string()).collect::<Vec<_>>().join(", ")
}

fn effect(one: &Effect) -> String {
    match one {
        Effect::Launch { program, args, .. } => format!("{program} {}", args.join(" ")),
        Effect::Terminal { program: None, .. } => "terminal".to_string(),
        Effect::Copy(text) => format!("copy {text}"),
        Effect::OpenUrl(url) => format!("open {url}"),
        Effect::Edit { path, line } => format!("edit {path}:{}", line.unwrap_or(0)),
        other => format!("{other:?}"),
    }
}

impl Ui {
    /// A word can be about something: `about:rule:0` is what that row says. A key
    /// of the config, such as `look.size`, is what the config has for it.
    pub fn tell(&mut self, word: &str) -> String {
        let (name, of) = word.split_once(':').unwrap_or((word, ""));
        match name {
            // The list and the search.
            "on" => {
                let at = self.with(|shell, _, cx| shell.list.read(cx).at);
                self.rows().get(at).map_or_else(String::new, |row| row.trim().to_string())
            }
            "has" | "rows" => all(self.rows().iter().map(|row| row.trim())),
            "nested" => self.rows().iter().filter(|row| row.starts_with(' ')).count().to_string(),
            "query" => self
                .with(|shell, _, cx| shell.list.read(cx).search.read(cx).text().trim().to_string()),
            "chips" => self.with(|shell, _, cx| all(&shell.list.read(cx).search.read(cx).chips)),
            "options" => self.with(|shell, _, cx| {
                all(shell.list.read(cx).search.read(cx).options.iter().map(|one| &one.text))
            }),
            "ages" => self.with(|shell, _, cx| {
                (shell.list.read(cx).ask.now - navgator_demo::NOW).to_string()
            }),
            "parts" | "title" => self.with(|shell, _, cx| {
                let list = shell.list.read(cx);
                let row = list.row_at(list.at).expect("an item").clone();
                let entries = &list.catalog.entries;
                match name {
                    "parts" => all(row.parts.iter().map(|&at| &entries[at].item.name)),
                    _ => list.title(&entries[row.entry], &row.parts).to_string(),
                }
            }),
            "height" => self.with(|_, _, cx| Look::get(cx).size.row.to_string()),
            "chosen" => self.with(|shell, _, cx| {
                yes(shell.list.read(cx).choice().is_some_and(|one| one.row.on))
            }),
            "editing" => self.with(|shell, _, cx| match shell.list.read(cx).editing() {
                Some(edit) => format!("yes {}", edit.problem.clone().unwrap_or_default()),
                None => "no".to_string(),
            }),
            // What Enter is for.
            "target" => self.with(|shell, _, _| {
                shell.target.as_ref().map(|item| item.name.clone()).unwrap_or_default()
            }),
            "many" => self.with(|shell, _, _| all(shell.many.iter().map(|item| &item.name))),
            "first" => self.with(|shell, _, _| {
                let first = shell.actions.first().map(|one| format!("{} {}", one.id, one.hint));
                first.unwrap_or_default().trim().to_string()
            }),
            "common" => self.with(|shell, _, _| shell.common[0].id.clone()),
            "tags" => all(&self.host.catalog().get(&id(of)).expect(of).item.tags),
            "marks" => {
                let mark = self.host.marked(&id(of));
                let opened = mark.opened.map(|_| "opened".to_string());
                let hidden = mark.hidden.map(|hidden| format!("hidden {hidden}"));
                all([mark.note, mark.name, opened, hidden].into_iter().flatten())
            }
            // The panel.
            "shown" => {
                let shown = self.with(|shell, _, _| shell.visible);
                assert_eq!(shown, platform::is_up());
                yes(shown)
            }
            "pane" => {
                let pane = self.with(|shell, _, _| shell.pane);
                format!("{pane:?}").to_lowercase()
            }
            "wide" => self.with(|shell, _, _| yes(shell.wide)),
            "above" => self.above().to_string(),
            "toast" => self.with(|shell, _, _| {
                shell.toast.as_ref().map_or_else(String::new, |toast| toast.text.to_string())
            }),
            "held" => self.with(|_, _, cx| yes(Look::get(cx).held.is_some())),
            "sign" => self.with(|_, _, cx| {
                let command = Command::named(of).expect("a command");
                Look::get(cx).key(&command.into()).expect("it has a key").signs()
            }),
            "surface" => self.with(|_, _, cx| Look::get(cx).palette.surface.to_string()),
            "rem" => self.with(|_, window, _| format!("{:.1}", f32::from(window.rem_size()))),
            "hints" => self.hints(),
            "hotkey" => platform::asked_hotkey(),
            "quit" => yes(platform::has_quit()),
            "eyes" => self.with(|shell, _, cx| {
                shell.list.read(cx).eyes.clone().update(cx, |eyes, cx| {
                    let mood = eyes.mood(cx);
                    let pupils = eyes.pose().pupils.map(|(x, y)| format!("{x:.1} {y:.1}"));
                    format!("{mood:?} {} {}", pupils[0], pupils[1])
                })
            }),
            // What came of it, since the last look.
            "ran" => all(take(&mut self.hands.lock().ran)),
            "did" => all(platform::performed().iter().map(effect)),
            "searched" => all(take(&mut self.hands.lock().searched)),
            "viewed" => all(take(&mut self.hands.lock().viewed)),
            "scans" => self.hands.lock().scans.to_string(),
            "running" => {
                let hands = self.hands.lock();
                let waiting = hands.waiting.iter().map(|sink| sink.cancel.is_cancelled());
                let looking = hands.looking.iter().map(|sink| sink.cancel.is_cancelled());
                all(waiting.chain(looking).map(|stopped| yes(!stopped)))
            }
            // That of the last shell, or of the one before it.
            "answer" | "answer-before" => match self
                .asked
                .iter()
                .rev()
                .nth(usize::from(name != "answer"))
                .expect("a shell asks")
                .try_recv()
            {
                Ok(reply) => format!("{reply:?}"),
                Err(error) => format!("{error:?}"),
            },
            // A menu and a form.
            "menu" => self.with(|shell, _, _| match &shell.overlay {
                Some(Overlay::Menu(menu)) => {
                    all(menu.shown.iter().map(|at| &menu.choices[*at].row.label))
                }
                _ => String::new(),
            }),
            "picks" => self.with(|shell, _, _| match &shell.overlay {
                Some(Overlay::Menu(menu)) => {
                    menu.choices[menu.shown[menu.at]].row.label.to_string()
                }
                _ => String::new(),
            }),
            // The button of a dialog that has the keyboard, and that of a row.
            "stop" => self.with(|shell, _, _| shell.stop.to_string()),
            "tool" => self.with(|shell, _, _| match &shell.overlay {
                Some(Overlay::Menu(menu)) => format!("{} {:?}", menu.at, menu.tool),
                _ => String::new(),
            }),
            "about" if of.is_empty() => self.with(|shell, _, _| match &shell.overlay {
                Some(Overlay::Menu(menu)) => {
                    menu.acting.as_ref().expect("actions").item.name.clone()
                }
                _ => String::new(),
            }),
            "for" => self.form(|form, _| form.job.name()),
            "kind" => self.form(|form, _| form.job.action.id.clone()),
            "result" => self.form(|form, _| form.outlook.result.clone()),
            "given" => self.form(|form, cx| form.fields.values(cx).remove(of).unwrap_or_default()),
            "fields" => self.form(|form, cx| {
                (0..form.fields.all.len())
                    .filter(|&at| form.fields.shows(at, cx))
                    .count()
                    .to_string()
            }),
            "active" => self.form(|form, _| {
                format!("{} {:?}", form.fields.active, form.fields.suggestions.picked)
            }),
            "problem" => self.problem(),
            "field" => self.edited(|editor, _| {
                editor.fields.field().map(|field| field.plan.key.to_string()).unwrap_or_default()
            }),
            "edits" => {
                let editor = self.editor();
                yes(editor.is_some())
            }
            "wrong" => self.edited(|editor, _| all(editor.fields.wrong.iter().map(|one| &one.1))),
            "typed" => self.edited(|editor, cx| format!("{:?}", editor.fields.typed(cx))),
            // The keys of a plugin in its form.
            "keys" => self.edited(|editor, _| {
                let all_ = editor.fields.all.iter().filter(|one| one.plan.key.starts_with("#key-"));
                all(all_.map(|one| format!("{}: {}", one.plan.label, one.plan.hint)))
            }),
            "says" => self.edited(|editor, _| {
                all(editor.about.iter().map(|(name, text)| format!("{name}: {text}")))
            }),
            "offers" => self.edited(|editor, _| {
                let all_ = editor.fields.suggestions.all.iter();
                all(all_.map(|one| format!("{}: {}", one.label, one.about)))
            }),
            "matches" => self.edited(|editor, _| {
                editor.matches.as_ref().map(|found| found.count.to_string()).unwrap_or_default()
            }),
            "trial" => self.edited(|editor, _| {
                let trial = editor.trial.as_ref();
                let trial = trial.map(|one| (one.found(), one.news(), yes(one.problem.is_some())));
                trial
                    .map(|(found, news, failed)| format!("{found}, {news}, failed {failed}"))
                    .unwrap_or_default()
            }),
            // The settings.
            "section" => self.settings(|page, _| page.section.title().to_lowercase()),
            "row" => self
                .settings(|page, _| page.row().map(|row| row.key.to_string()).unwrap_or_default()),
            "shows" | "rows-shown" => all(self.keys_shown()),
            "picked" => {
                self.settings(|page, _| page.picked.clone().unwrap_or_default().to_string())
            }
            "how" => self.settings(|page, cx| page.how(cx).unwrap_or_default().to_string()),
            "searches" => self.settings(|page, _| yes(page.searches())),
            "about" => self.setting(of, |row| row.about.to_string()),
            "label" => self.setting(of, |row| row.label.to_string()),
            "value" => self.setting(of, |row| row.value.to_string()),
            "broken" => self.setting(of, |row| yes(row.problem.is_some())),
            "off" if !of.is_empty() => self.setting(of, |row| yes(row.off)),
            "loads" => self.setting(of, |row| yes(row.loading)),
            "on-off" => self.setting(of, |row| match &row.control {
                Control::Switch { on, .. } => yes(*on),
                Control::Choice { all, on } => all[*on].0.to_string(),
                Control::Keys(keys) => all(keys.iter().map(|key| key.chord.to_string())),
                _ => String::new(),
            }),
            "bound" => {
                all(self.host.config().keys.iter().map(|(key, name)| format!("{key} {name}")))
            }
            "shortcuts" => all(self.host.config().shortcuts.keys()),
            "file" => {
                let text = self.host.world().read(Place::Config, FILE).expect("readable");
                let text = text.unwrap_or_default();
                if text == self.config {
                    "same".to_string()
                } else {
                    text
                }
            }
            "written" => {
                let text = self.host.world().read(Place::User, of).expect("readable");
                text.or(self.host.world().read(Place::Config, of).expect("readable"))
                    .unwrap_or_default()
            }
            "trouble" => {
                let catalog = self.host.catalog();
                all(catalog.sources.iter().filter_map(|one| one.problem.as_ref()))
            }
            "state" => {
                let catalog = self.host.catalog();
                let item = &catalog.get(&ItemId::new(of)).expect(of).item;
                item.state.as_ref().map(|state| state.text.clone()).unwrap_or_default()
            }
            "cached" => yes(self.host.world().size(Place::Cache) > 0),
            "item" => yes(self.host.catalog().get(&ItemId::new(of)).is_some()),
            // The previews.
            "tabs" => self.with(|shell, _, cx| shell.preview.read(cx).describe_tabs(cx)),
            "below" => self.with(|shell, _, cx| shell.below.read(cx).describe_tabs(cx)),
            "tab" => {
                let tabs = self.tell("tabs");
                let on = tabs.split(' ').find_map(|tab| tab.strip_prefix('*')).unwrap_or_default();
                on.trim_end_matches(['!', '~', '?']).to_string()
            }
            "body" => self.with(|shell, _, cx| shell.preview.read(cx).describe_body()),
            "items" => self.with(|shell, _, cx| {
                let panes = [&shell.preview, &shell.below].map(|pane| pane.read(cx).item.clone());
                all(panes.into_iter().flatten().map(|item| item.name.clone()))
            }),
            "paints" => self.with(|shell, _, cx| {
                let panes =
                    [&shell.preview, &shell.below].map(|pane| pane.read(cx).paints_page(cx));
                all(panes.map(yes))
            }),
            "typing" => self.with(|shell, _, cx| yes(shell.preview.read(cx).has_page_focus(cx))),
            "ended" => self.with(|shell, _, cx| yes(shell.preview.read(cx).is_at_end())),
            "asked" => self.hands.lock().loading.len().to_string(),
            _ if word.contains('.') || matches!(word, "off" | "sources" | "rules") => {
                let config = serde_json::to_value(&*self.host.config()).expect("a config");
                match config.pointer(&format!("/{}", word.replace('.', "/"))) {
                    Some(serde_json::Value::String(text)) => text.clone(),
                    value => value.map(ToString::to_string).unwrap_or_default(),
                }
            }
            _ => panic!("nobody knows {word}"),
        }
    }

    /// The names of the rows, with two spaces for each level.
    pub fn rows(&mut self) -> Vec<String> {
        self.with(|shell, _, cx| {
            let list = shell.list.read(cx);
            let lines = list.lines.iter().enumerate();
            let lines = lines.map(|(at, line)| match (line, list.row(at)) {
                (_, Some(Row::Item(row))) => {
                    let name = &list.catalog.entries[row.entry].item.name;
                    format!("{}{name}", "  ".repeat(row.depth))
                }
                (_, Some(Row::More { hidden, .. })) => format!("+{hidden} more"),
                (_, Some(Row::Title(title))) => format!("# {title}"),
                (Line::Choice(at), _) => list.choices[*at].row.label.to_string(),
                _ => "+ Add a source".to_string(),
            });
            lines.collect()
        })
    }

    fn above(&mut self) -> &'static str {
        self.with(|shell, _, _| match &shell.overlay {
            None => "nothing",
            Some(Overlay::Menu(menu)) if menu.acting.is_some() => "actions",
            Some(Overlay::Menu(_)) => "menu",
            Some(Overlay::Form(form)) if form.kinds.is_some() => "create",
            Some(Overlay::Themes(_)) => "themes",
            Some(Overlay::Form(_)) => "form",
            Some(Overlay::Confirm(question)) if question.flows.len() > 1 => "many",
            Some(Overlay::Confirm(_)) => "confirm",
            Some(Overlay::Progress(_)) => "progress",
            Some(Overlay::Problem(..)) => "problem",
            Some(Overlay::Keys) => "keys",
            Some(Overlay::Presets(_)) => "presets",
            Some(Overlay::Record(_)) => "record",
            Some(Overlay::Settings(_)) => "settings",
        })
    }

    fn form(&mut self, read: impl FnOnce(&Form, &gpui::App) -> String) -> String {
        self.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Form(form)) => read(form, cx),
            _ => String::new(),
        })
    }

    pub fn page(&mut self) -> Option<Entity<Page>> {
        self.with(|shell, _, _| match &shell.overlay {
            Some(Overlay::Settings(page)) => Some(page.clone()),
            _ => None,
        })
    }

    pub fn settings<R: Default>(&mut self, read: impl FnOnce(&Page, &gpui::App) -> R) -> R {
        let page = self.page();
        page.map(|page| self.with(|_, _, cx| read(page.read(cx), cx))).unwrap_or_default()
    }

    fn setting(&mut self, key: &str, read: impl FnOnce(&Setting) -> String) -> String {
        self.settings(|page, _| {
            let mut rows = page.parts.iter().filter_map(|part| part.row());
            rows.find(|row| row.key == key).map(read).unwrap_or_default()
        })
    }

    pub fn keys_shown(&mut self) -> Vec<String> {
        self.settings(|page, _| {
            page.parts.iter().filter_map(|part| Some(part.row()?.key.to_string())).collect()
        })
    }

    /// The editor of the settings, or that of the menu.
    pub fn editor(&mut self) -> Option<Entity<Editor>> {
        let page = self.page();
        self.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Menu(menu)) => menu.editor().cloned(),
            _ => page.and_then(|page| page.read(cx).editor.clone()),
        })
    }

    fn edited(&mut self, read: impl FnOnce(&Editor, &gpui::App) -> String) -> String {
        let editor = self.editor();
        editor.map(|editor| self.with(|_, _, cx| read(editor.read(cx), cx))).unwrap_or_default()
    }

    /// What went wrong, at a row, in a form or in a dialog.
    fn problem(&mut self) -> String {
        let (editor, page) = (self.editor(), self.page());
        self.with(|shell, _, cx| {
            let own = match &shell.overlay {
                Some(Overlay::Form(form)) => form.problem.clone(),
                _ => page.and_then(|page| Some(page.read(cx).problem.as_ref()?.1.clone())),
            };
            let edited = editor.and_then(|editor| editor.read(cx).problem.clone());
            own.or(edited).map(|problem| problem.to_string()).unwrap_or_default()
        })
    }

    /// What the keys in the footer do.
    fn hints(&mut self) -> String {
        let page = self.page();
        self.with(|shell, _, cx| match page {
            Some(page) => {
                let hints = page.update(cx, |page, cx| page.hinted(cx));
                all(hints.into_iter().map(|(_, label)| label))
            }
            None => all(shell.hinted(cx).into_iter().map(|(command, _)| command.id())),
        })
    }
}
