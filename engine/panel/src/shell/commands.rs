//! What each command does.

use super::{
    menu::is_about_items,
    settings::{SettingsEvent, Spot},
    Menu, Overlay, PaneId, Section, Shell,
};
use crate::{
    choice::Pick,
    list::{EditKind, Line},
    setting,
    ui::Does,
};
use gpui::{Context, Window};
use navgator_core::{
    command::Command,
    flow::Job,
    item::kind,
    plugin::{Action, Effect},
    problem::Problem,
    remote::Reply,
};

impl Shell {
    pub fn run(&mut self, does: &Does, window: &mut Window, cx: &mut Context<Self>) {
        match does {
            Does::Command(command) => self.command(*command, window, cx),
            Does::Action(action, item) => {
                // A way out of a problem closes the problem.
                if matches!(self.overlay, Some(Overlay::Problem(_))) {
                    self.close(window, cx);
                }
                self.start(Job::new((**action).clone(), item.clone()), window, cx);
            }
        }
        self.keep_focus(window, cx);
    }

    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if self.list.update(cx, |list, cx| list.command(command, cx)) {
            return;
        }
        let panes = match command {
            Command::ForgetSites => self.previews().to_vec(),
            // The page that arranges both rows is in the upper one.
            Command::AddPreview => vec![self.preview.clone()],
            _ => vec![self.preview_of(self.pane).clone()],
        };
        let mut shown = false;
        for preview in panes {
            shown |= preview.update(cx, |preview, cx| preview.command(command, window, cx));
        }
        if shown {
            return;
        }
        match command {
            Command::Open => self.open(window, cx),
            Command::Actions => self.show_actions(window, cx),
            Command::Create => self.show_create_sheet(None, window, cx),
            Command::Copy => self.copy(window, cx),
            Command::CopyPath => self.copy_path(cx),
            Command::OpenPage => self.open_page(cx),
            Command::EditTags => self.edit(EditKind::Tags, window, cx),
            Command::EditNote => self.edit(EditKind::Note, window, cx),
            Command::Rename => self.edit(EditKind::Name, window, cx),
            Command::Hide => self.hide(cx),
            Command::TakeAway => {
                let takes = |all: &[Action]| all.iter().find(|one| one.takes_away).cloned();
                self.start_that(takes, "Nothing here takes it away".to_string(), window, cx);
            }
            Command::StepInside => self.step_inside(window, cx),
            Command::StepOut => {
                self.list.update(cx, |list, cx| list.step_out(window, cx));
                self.focus(PaneId::List, window, cx);
            }
            Command::Presets => self.show_presets(window, cx),
            Command::NextPane | Command::PreviousPane => {
                let (panes, at) = self.path(cx);
                let by = if command == Command::NextPane { 1 } else { panes.len() - 1 };
                self.focus(panes[(at + by) % panes.len()], window, cx);
            }
            Command::FocusList => self.focus(PaneId::List, window, cx),
            Command::FocusPreview => self.focus(PaneId::Preview, window, cx),
            // There is nothing to see beside a row that is no item.
            Command::LookInside if self.list.read(cx).is_button() => self.open(window, cx),
            Command::LookInside if self.preview.read(cx).item.is_none() => {}
            Command::LookInside => self.focus(PaneId::Preview, window, cx),
            Command::Pin => self.pin(window, cx),
            Command::ContextMenu => self.context_here(window, cx),
            Command::WidePreview => {
                let wide = !self.wide;
                if self.pane == PaneId::List {
                    self.focus(PaneId::Preview, window, cx);
                }
                self.wide = wide;
            }
            Command::Sort => {
                let menu = Menu::new("Sort", setting::SORT.choices(&self.config));
                self.show_menu(menu, window, cx);
            }
            Command::Density => {
                let menu = Menu::new("Row height", setting::DENSITY.choices(&self.config));
                self.show_menu(menu, window, cx);
            }
            Command::Group => {
                for choice in setting::GROUP.choices(&self.config) {
                    self.pick(choice.pick, window, cx);
                }
            }
            Command::Commands => {
                self.focus(PaneId::List, window, cx);
                self.set_search(">", window, cx);
            }
            Command::Themes => self.show_themes(window, cx),
            Command::Settings => self.open_settings(Section::Look, window, cx),
            Command::Sources => self.open_settings(Section::Sources, window, cx),
            Command::OpenConfig => self.open_config(cx),
            Command::OpenInFile => {
                if let Some(page) = self.settings() {
                    page.update(cx, |page, cx| page.open_in_file(cx));
                }
            }
            Command::Undo | Command::Redo => {
                if let Some(page) = self.settings() {
                    page.update(cx, |page, cx| page.step(command == Command::Redo, cx));
                }
            }
            Command::Keys => self.show_overlay(Overlay::Keys, window, cx),
            Command::Bigger => self.zoom(super::Saved::bigger, cx),
            Command::Smaller => self.zoom(super::Saved::smaller, cx),
            Command::NormalSize => self.zoom(|saved| saved.zoom = 1., cx),
            Command::Refresh => self.host.renew(),
            Command::FreshConfig => match self.host.fresh_config() {
                Ok(Some(name)) => self.say(format!("Your old config is in {name}"), cx),
                Ok(None) => {}
                Err(problem) => self.trouble(problem, cx),
            },
            Command::Back => self.back(window, cx),
            Command::Leave => self.dismiss(false, window, cx),
            // The button of the footer; the editor takes the key itself.
            Command::Confirm if self.list.read(cx).editing().is_some() => {
                self.list.update(cx, |list, cx| list.commit_edit(window, cx));
            }
            // The list, the preview, a menu or a form does the others.
            _ => {
                if let Some(at) = Command::TABS.iter().position(|tab| *tab == command) {
                    self.go_to_tab(at, cx);
                }
            }
        }
        cx.notify();
    }

    /// The tabs of both rows count as one line.
    fn go_to_tab(&mut self, at: usize, cx: &mut Context<Self>) {
        let upper = self.preview.read(cx).shown().len();
        let (preview, at) = match at.checked_sub(upper) {
            Some(at) => (self.below.clone(), at),
            None => (self.preview.clone(), at),
        };
        preview.update(cx, |preview, cx| {
            if at < preview.shown().len() {
                preview.pick(at, cx);
            }
        });
    }

    /// One step back: from a dialog to the panes, from the preview to the
    /// list, from a search to everything, and then away.
    pub(super) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_some() {
            self.go_back(window, cx);
        } else if self.list.read(cx).editing().is_some() {
            self.list.update(cx, |list, cx| list.cancel_edit(window, cx));
        } else if self.pane != PaneId::List {
            let preview = self.preview_of(self.pane).clone();
            if !preview.update(cx, |preview, cx| preview.leave_page(window, cx)) {
                self.focus(PaneId::List, window, cx);
            }
        } else if self.list.update(cx, |list, cx| list.choose_one(cx)) {
        } else if self.list.read(cx).search.read(cx).is_empty() {
            if !self.list.update(cx, |list, cx| list.step_out(window, cx)) {
                self.dismiss(true, window, cx);
            }
        } else {
            self.set_search("", window, cx);
        }
    }

    fn zoom(&mut self, change: impl FnOnce(&mut super::Saved), cx: &mut Context<Self>) {
        change(&mut self.saved);
        self.check(self.saved.save(&self.host), cx);
        let zoom = self.saved.zoom;
        if let Some(page) = self.settings() {
            page.update(cx, |page, cx| page.zoomed(zoom, cx));
        }
        self.say(format!("{:.0} %", zoom * 100.), cx);
        self.apply_look(cx);
    }

    // ---------------------------------------------------------------- open

    /// Enter: a command, a group that unfolds, or the first action.
    pub(super) fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.read(cx);
        if let Some(choice) = list.choice() {
            let pick = choice.pick.clone();
            let item = list.item().map(|item| item.id.clone());
            self.set_search("", window, cx);
            // Without the search it can have no row, or stand elsewhere.
            let about = matches!(&pick, Pick::Does(Does::Command(one)) if is_about_items(*one));
            if let Some(id) = item.filter(|_| about) {
                self.list.update(cx, |list, cx| list.want(id, cx));
                self.selected(window, cx);
            }
            return self.pick(pick, window, cx);
        }
        // The item from before is still there for the commands, but nobody sees
        // it as the choice of Enter.
        if list.search.read(cx).command().is_some() {
            return self.say("No command matches", cx);
        }
        if list.waiting().is_none() {
            // An empty list has only the button for the first source.
            let empty = list.lines.is_empty() && !list.busy && list.search.read(cx).is_empty();
            if empty || list.lines.get(list.at) == Some(&Line::Add) {
                return self.open_settings(Section::Sources, window, cx);
            }
        } else if list.item().is_none() {
            return self.say("It is not in the list yet", cx);
        }
        if !self.many.is_empty() && !self.is_picking() {
            return match self.common.first().cloned() {
                Some(action) => self.start_many(&action, window, cx),
                None => self.say("Nothing opens all of them", cx),
            };
        }
        let at = list.at;
        let Some(target) = self.target.clone() else {
            self.list.update(cx, |list, cx| list.show_more(cx));
            return;
        };
        if let (true, Some(path)) = (self.is_picking(), &target.path) {
            if let Some(super::Caller::Pick(answer)) = self.caller.take() {
                answer(Reply::Picked(path.clone()));
            }
            self.dismiss(true, window, cx);
        } else if kind::only_holds(&target.kind) {
            self.list.update(cx, |list, cx| list.toggle(at, cx));
        } else if let Some(action) = self.actions.first() {
            self.start(Job::new(action.clone(), Some(target)), window, cx);
        } else {
            let problem = Problem::new(format!("Nothing can open {}", target.name));
            self.trouble(problem.because("No plugin and none of your actions fits it."), cx);
        }
    }

    pub(super) fn pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        match pick {
            Pick::Does(does) => self.run(&does, window, cx),
            Pick::Set { path, value, what } => {
                self.check(self.host.set(&what, path, &value), cx);
            }
            Pick::Theme(id) => {
                self.check(self.host.use_theme(self.host.themes().get(&id)), cx);
            }
            Pick::Settings(section) => self.open_settings(section, window, cx),
            Pick::Copy(text) => self.copy_text(text.clone(), &text, cx),
            Pick::Effect(effect) => self.perform(effect, cx),
            Pick::Many(action) => self.start_many(&action, window, cx),
            Pick::Action(what) => self.do_action(what, window, cx),
            Pick::One => {
                self.list.update(cx, |list, cx| list.choose_one(cx));
            }
            Pick::Go(id) => {
                self.focus(PaneId::List, window, cx);
                self.go(id, window, cx);
            }
            Pick::Filter { off, on } => {
                let search = self.list.read(cx).search.clone();
                search.update(cx, |search, cx| search.swap(off, on, cx));
            }
            Pick::Tab(pane, item, key, what) => {
                let shows = &self.preview_of(pane).read(cx).item;
                if shows.as_ref().is_none_or(|shows| shows.id != item) {
                    return self.say("The preview shows something else by now", cx);
                }
                self.do_tab(pane, &key, &what, window, cx);
            }
        }
    }

    /// Open the config in the editor of the user. What they save there shows at
    /// once.
    fn open_config(&mut self, cx: &mut Context<Self>) {
        if self.check(self.host.ensure_config(), cx) {
            self.open_spot(&Spot::config([]), cx);
        }
    }

    pub(super) fn open_spot(&mut self, spot: &Spot, cx: &mut Context<Self>) {
        for event in spot.open(&self.host) {
            match event {
                SettingsEvent::Do(effect) => self.perform(effect, cx),
                SettingsEvent::Say(text) => self.say(text, cx),
                SettingsEvent::Go(_) => {}
            }
        }
    }

    // ---------------------------------------------------------------- copy

    fn copy_text(&mut self, text: String, said: &str, cx: &mut Context<Self>) {
        self.say(format!("Copied {said}"), cx);
        self.perform(Effect::Copy(text), cx);
    }

    /// What the keyboard is on: a row of the preview, else the path.
    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.row_text(cx) {
            Some(text) => self.copy_text(text.clone(), &text, cx),
            // It has no path, and people expect what they copied before.
            None if self.many.is_empty() && self.is_the_thing() => {
                self.start_named(&"copy".into(), window, cx)
            }
            None => self.copy_path(cx),
        }
    }

    /// The text of the row that the keyboard is on in a preview.
    pub(super) fn row_text(&self, cx: &gpui::App) -> Option<String> {
        match self.pane {
            PaneId::List => None,
            pane => self.preview_of(pane).read(cx).row_text(),
        }
    }

    fn is_the_thing(&self) -> bool {
        self.target.as_ref().is_some_and(|item| self.host.kind(&item.kind).itself)
    }

    fn copy_path(&mut self, cx: &mut Context<Self>) {
        let many = !self.many.is_empty();
        let items = if many { &self.many[..] } else { self.target.as_slice() };
        let paths = items.iter().filter_map(|item| item.path.as_ref().or(item.url.as_ref()));
        let paths = paths.cloned().collect::<Vec<_>>();
        let said = match (&paths[..], many) {
            ([], true) => return self.say("There are no paths to copy", cx),
            ([], false) => return self.say("There is no path to copy", cx),
            (all, true) => format!("{} paths", all.len()),
            (all, false) => self.host.world().show_path(&all[0]),
        };
        self.copy_text(paths.join("\n"), &said, cx);
    }

    fn open_page(&mut self, cx: &mut Context<Self>) {
        // A worktree has the page of its repo.
        let catalog = self.host.catalog();
        let mut at = self.about(cx).and_then(|item| catalog.at(&item.id));
        while let Some(entry) = at.map(|at| &catalog.entries[at]) {
            if let Some(url) = &entry.item.url {
                return self.perform(Effect::OpenUrl(url.clone()), cx);
            }
            at = entry.parent;
        }
        self.say("It has no page", cx);
    }

    // --------------------------------------------------------------- marks

    fn edit(&mut self, kind: EditKind, window: &mut Window, cx: &mut Context<Self>) {
        // The editor stands in the list, so the item must have a line there.
        if let Some(item) = self.about_row(cx) {
            self.focus(PaneId::List, window, cx);
            self.go(item.id.clone(), window, cx);
        }
        if kind != EditKind::Tags && !self.many.is_empty() {
            return self.say("This is for one item at a time", cx);
        }
        let Some(item) = self.about(cx) else {
            return self.say("Nothing is selected", cx);
        };
        // The field stands in the row of the item.
        if self.about_pinned(cx).is_some() {
            self.go(item.id.clone(), window, cx);
        }
        self.focus(PaneId::List, window, cx);
        self.list.update(cx, |list, cx| list.start_edit(kind, &item, window, cx));
    }

    /// Hide what is selected, or show it again when all of it is hidden.
    fn hide(&mut self, cx: &mut Context<Self>) {
        let one = self.about(cx).filter(|_| self.many.is_empty());
        let ids = match &one {
            Some(item) => vec![item.id.clone()],
            None => self.list.read(cx).chosen_ids(),
        };
        if ids.is_empty() {
            return self.say("Nothing is selected", cx);
        }
        let catalog = self.host.catalog();
        let hide =
            !ids.iter().all(|id| catalog.get(id).is_some_and(|entry| entry.hidden.is_some()));
        for id in &ids {
            if !self.check(self.host.mark(id, |mark| mark.hidden = Some(hide)), cx) {
                return;
            }
        }
        let count = ids.len();
        self.say(
            match (&one, hide) {
                (Some(item), true) => format!("{} is hidden. A search still finds it.", item.name),
                (Some(item), false) => format!("{} shows again", item.name),
                (None, true) => format!("{count} items are hidden. A search still finds them."),
                (None, false) => format!("{count} items are back in the list."),
            },
            cx,
        );
        if one.is_none() {
            // They have no rows any more.
            self.list.update(cx, |list, cx| list.choose_one(cx));
        }
    }
}
