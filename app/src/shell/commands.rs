//! What each command does.

use super::{
    overlay::is_about_items, settings, News, Overlay, PaneId, Request, Section, Shell, LEARNS,
};
use crate::{
    choice::{self, Pick},
    ui::Does,
};
use gpui::{Context, Window};
use navgator_core::{
    command::Command,
    config::FILE,
    item::{kind, Item, ItemId},
    plugin::Effect,
    problem::Problem,
    remote::Reply,
};
use std::{collections::BTreeMap, sync::Arc};

impl Shell {
    pub fn run(&mut self, does: &Does, window: &mut Window, cx: &mut Context<Self>) {
        match does {
            Does::Command(command) => self.command(*command, window, cx),
            Does::Action(action, item) => {
                // A way out of a problem closes the problem.
                if matches!(self.overlay, Some(Overlay::Problem(..))) {
                    self.close(window, cx);
                }
                self.start((**action).clone(), item.clone(), window, cx);
            }
        }
        self.keep_focus(window, cx);
    }

    pub fn command(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        let moved = self.list.update(cx, |list, cx| list.command(command, cx));
        if moved {
            return;
        }
        // The page that arranges both rows is in the upper one.
        let pane = match command {
            Command::AddPreview => PaneId::Preview,
            _ => self.pane,
        };
        let preview = self.preview_of(pane).clone();
        let shown = preview.update(cx, |preview, cx| preview.command(command, window, cx));
        if command == Command::ForgetSites {
            let other = match pane {
                PaneId::Below => &self.preview,
                _ => &self.below,
            };
            let other = other.clone();
            other.update(cx, |other, cx| other.command(command, window, cx));
        }
        if shown {
            return;
        }
        match command {
            Command::Open => self.open(window, cx),
            Command::Actions => self.show_actions(window, cx),
            Command::Create => self.show_create_sheet(None, window, cx),
            Command::Copy => self.copy(window, cx),
            Command::CopyPath => self.copy_path(window, cx),
            Command::OpenPage => self.open_page(window, cx),
            Command::Rename | Command::EditNote if !self.many.is_empty() => {
                self.say("This is for one item at a time", window, cx);
            }
            Command::EditTags => self.with_item(Self::inline_edit_tags, window, cx),
            Command::EditNote => self.with_item(Self::inline_edit_note, window, cx),
            Command::Rename => self.with_item(Self::inline_edit_name, window, cx),
            Command::Hide if !self.many.is_empty() => self.hide_many(window, cx),
            Command::Hide => self.with_item(Self::toggle_hidden, window, cx),
            Command::NextPane | Command::PreviousPane => {
                let mut panes = vec![PaneId::List];
                panes.extend((!self.skips_upper(cx)).then_some(PaneId::Preview));
                panes.extend(self.has_below(cx).then_some(PaneId::Below));
                let at = panes.iter().position(|pane| *pane == self.pane);
                let by = if command == Command::NextPane {
                    1
                } else {
                    panes.len() - 1
                };
                let next = (at.unwrap_or(0) + by) % panes.len();
                self.focus(panes[next], window, cx);
            }
            Command::FocusList => self.focus(PaneId::List, window, cx),
            Command::FocusPreview => self.focus(PaneId::Preview, window, cx),
            // There is nothing to see beside a row that is no item.
            Command::LookInside if self.list.read(cx).is_button() => self.open(window, cx),
            Command::LookInside if self.preview.read(cx).item.is_none() => {}
            Command::LookInside => self.focus(PaneId::Preview, window, cx),
            Command::Pin => self.pin(window, cx),
            tab if Command::TABS.contains(&tab) => {
                let at = Command::TABS.iter().position(|one| *one == tab);
                self.go_to_tab(at.unwrap_or(0), cx);
            }
            Command::ContextMenu => self.context_here(window, cx),
            Command::WidePreview => {
                let wide = !self.wide;
                if self.pane == PaneId::List {
                    self.focus(PaneId::Preview, window, cx);
                }
                self.wide = wide;
            }
            Command::Sort => {
                let choices = choice::sorts(self.config.list.sort);
                self.show_menu("Sort", choices, window, cx);
            }
            Command::Group => {
                let group = !self.config.list.group;
                let what = format!("Group by folder: {}", if group { "on" } else { "off" });
                self.set(&what, "list.group", &group.into(), window, cx);
            }
            // The preview of git lists them. It takes this command itself when
            // it can show them at once.
            Command::Remotes => {
                self.focus(PaneId::Preview, window, cx);
                self.say("The Git preview lists the branches", window, cx);
            }
            Command::Commands => {
                self.focus(PaneId::List, window, cx);
                self.set_search(">", window, cx);
            }
            Command::Themes => self.show_themes(window, cx),
            Command::Settings => self.open_settings(Section::Look, window, cx),
            Command::OpenConfig => self.open_config(window, cx),
            Command::Undo | Command::Redo => {
                if let Some(page) = self.settings() {
                    page.update(cx, |page, cx| page.step(command == Command::Redo, cx));
                }
            }
            Command::Sources => self.open_settings(Section::Sources, window, cx),
            Command::Keys => {
                let names = self.action_names();
                self.show_overlay(Overlay::Keys(names), window, cx);
            }
            Command::Density => {
                let choices = choice::densities(self.config.look.density);
                self.show_menu("Row height", choices, window, cx);
            }
            Command::Bigger => self.zoom(super::Saved::bigger, window, cx),
            Command::Smaller => self.zoom(super::Saved::smaller, window, cx),
            Command::NormalSize => self.zoom(|saved| saved.zoom = 1., window, cx),
            Command::Refresh => self.host.renew(),
            Command::FreshConfig => match self.host.fresh_config() {
                Ok(Some(name)) => self.say(format!("Your old config is in {name}"), window, cx),
                Ok(None) => {}
                Err(problem) => self.trouble(problem, window, cx),
            },
            Command::Back => self.back(window, cx),
            Command::Leave => self.dismiss(false, window, cx),
            // The button of the footer; the editor takes the key itself.
            Command::Confirm if self.list.read(cx).editing().is_some() => {
                self.list
                    .update(cx, |list, cx| list.commit_edit(window, cx));
            }
            // The list, the preview, a menu or a form does these.
            _ => {}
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

    /// Keep the preview in the lower row while the user looks at other items.
    /// The upper row then has all previews, or some could not be compared.
    fn pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.below.read(cx).pinned().is_some() {
            return self.unpin(window, cx);
        }
        let pane = match self.skips_upper(cx) {
            true => PaneId::Below,
            false => self.pane,
        };
        let preview = self.preview_of(pane).read(cx);
        let (Some(item), Some(key)) = (preview.item.clone(), preview.tab()) else {
            return self.say("There is no preview to keep", window, cx);
        };
        self.keep(item, key, window, cx);
    }

    pub(super) fn keep(
        &mut self,
        item: Arc<Item>,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.below
            .update(cx, |below, cx| below.pin(Some((item, key)), cx));
        self.preview
            .update(cx, |preview, cx| preview.set_whole(true, cx));
        self.focus(PaneId::List, window, cx);
    }

    pub(super) fn unpin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.below.read(cx).pinned().is_none() {
            return;
        }
        let item = self.preview.read(cx).item.clone();
        self.below.update(cx, |below, cx| {
            below.pin(None, cx);
            // Its row starts over with the selected item.
            below.show(None, window, cx);
            below.show(item, window, cx);
        });
        self.preview
            .update(cx, |preview, cx| preview.set_whole(false, cx));
        self.selected(window, cx);
    }

    /// One step back: from a dialog to the panes, from the preview to the
    /// list, from a search to everything, and then away.
    pub(super) fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.overlay.is_some() {
            return self.go_back(window, cx);
        }
        if self.list.read(cx).editing().is_some() {
            return self
                .list
                .update(cx, |list, cx| list.cancel_edit(window, cx));
        }
        if self.pane != PaneId::List {
            let preview = self.preview_of(self.pane).clone();
            if preview.update(cx, |preview, cx| preview.leave_page(window, cx)) {
                return;
            }
            return self.focus(PaneId::List, window, cx);
        }
        if self.list.update(cx, |list, cx| list.choose_one(cx)) {
            return;
        }
        if self.list.read(cx).search.read(cx).is_empty() {
            self.dismiss(true, window, cx);
        } else {
            self.set_search("", window, cx);
        }
    }

    /// What the actions with a key are called, by their ids.
    fn action_names(&self) -> BTreeMap<String, String> {
        let mut names = BTreeMap::new();
        for brings in self.host.brings().into_values() {
            names.extend(brings.actions);
        }
        // Those of the config are known also when they are for other items.
        let own = self.config.actions.iter();
        names.extend(
            own.filter(|one| !one.label.is_empty())
                .map(|one| (one.id.clone(), one.label.clone())),
        );
        names.extend(
            self.actions
                .iter()
                .map(|one| (one.id.clone(), one.label.clone())),
        );
        names
    }

    fn zoom(
        &mut self,
        change: impl FnOnce(&mut super::Saved),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        change(&mut self.saved);
        if let Err(problem) = self.saved.save(&self.host) {
            self.trouble(problem, window, cx);
        }
        let zoom = self.saved.zoom;
        if let Some(page) = self.settings() {
            page.update(cx, |page, cx| page.zoomed(zoom, cx));
        }
        self.say(format!("{:.0} %", zoom * 100.), window, cx);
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
            return self.say("No command matches", window, cx);
        }
        // An empty list has only the button for the first source.
        let hidden = list.waiting().is_some();
        let first = list.lines.is_empty() && !list.busy && list.search.read(cx).is_empty();
        if !hidden && (first || list.lines.get(list.at) == Some(&crate::list::Line::Add)) {
            return self.open_settings(Section::Sources, window, cx);
        }
        if hidden && list.item().is_none() {
            return self.say("It is not in the list yet", window, cx);
        }
        if !self.many.is_empty() && self.picking.is_none() {
            let first = self.common.first();
            return match first.map(|one| (one.plugin.clone(), one.id.clone())) {
                Some((plugin, id)) => self.start_many(&plugin, &id, window, cx),
                None => self.say("Nothing opens all of them", window, cx),
            };
        }
        let at = list.at;
        let Some(target) = self.target.clone() else {
            self.list.update(cx, |list, cx| list.show_more(cx));
            return;
        };
        if let Some(answer) = self.picking.take_if(|_| target.path.is_some()) {
            answer(Reply::Picked(target.path.clone().unwrap_or_default()));
            return self.dismiss(true, window, cx);
        }
        if target.kind == kind::GROUP {
            return self.list.update(cx, |list, cx| list.toggle(at, cx));
        }
        match self.actions.first().cloned() {
            Some(action) => self.start(action, Some(target), window, cx),
            None => {
                let problem = Problem::new(format!("Nothing can open {}", target.name))
                    .because("No plugin and none of your actions fits it.");
                self.trouble(problem, window, cx);
            }
        }
    }

    pub(super) fn pick(&mut self, pick: Pick, window: &mut Window, cx: &mut Context<Self>) {
        match pick {
            Pick::Does(does) => self.run(&does, window, cx),
            Pick::Run(action, item) => self.start((*action).clone(), item, window, cx),
            Pick::Set(key, value) => {
                let name = key.rsplit('.').next().unwrap_or(key).replace('_', " ");
                let what = match value.as_str() {
                    Some(value) => format!("{name}: {value}"),
                    None => format!("{name}: {value}"),
                };
                self.set(&what, key, &value, window, cx);
            }
            Pick::Settings(section) => self.open_settings(section, window, cx),
            Pick::Copy(text) => {
                self.say(format!("Copied {text}"), window, cx);
                self.perform(Effect::Copy(text), window, cx);
            }
            Pick::Effect(effect) => self.perform(effect, window, cx),
            Pick::Many(plugin, id) => self.start_many(&plugin, &id, window, cx),
            Pick::One => {
                self.list.update(cx, |list, cx| list.choose_one(cx));
            }
            Pick::Go(id) => {
                self.focus(PaneId::List, window, cx);
                self.go(id, window, cx);
            }
            Pick::Filter { off, on } => {
                let search = self.list.read(cx).search.clone();
                search.update(cx, |search, cx| search.swap(off, on, window, cx));
            }
            Pick::Tab(pane, item, key, what) => {
                let shows = &self.preview_of(pane).read(cx).item;
                if shows.as_ref().is_none_or(|shows| shows.id != item) {
                    return self.say("The preview shows something else by now", window, cx);
                }
                self.do_tab(pane, &key, &what, window, cx);
            }
        }
    }

    pub(super) fn show_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.many.is_empty() {
            return self.show_many(None, window, cx);
        }
        self.show_action_menu(window, cx);
    }

    fn inline_edit_tags(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        self.start_inline_edit(crate::list::EditKind::Tags, item, window, cx);
    }

    fn inline_edit_note(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        self.start_inline_edit(crate::list::EditKind::Note, item, window, cx);
    }

    fn inline_edit_name(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        self.start_inline_edit(crate::list::EditKind::Name, item, window, cx);
    }

    fn start_inline_edit(
        &mut self,
        kind: crate::list::EditKind,
        item: &Item,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The field stands in the row of the item.
        if self
            .about_pinned(cx)
            .is_some_and(|pinned| pinned.id == item.id)
        {
            self.go(item.id.clone(), window, cx);
        }
        self.focus(PaneId::List, window, cx);
        let item = item.clone();
        self.list
            .update(cx, |list, cx| list.start_edit(kind, &item, window, cx));
    }

    /// Open the config in the editor of the user. What they save there shows at
    /// once.
    fn open_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(problem) = settings::ensure_config(&self.host) {
            return self.trouble(problem, window, cx);
        }
        match settings::open_effect(&self.host, FILE) {
            Some(effect) => self.perform(effect, window, cx),
            None => self.say("There are no files here", window, cx),
        }
    }

    /// What the keyboard is on: a row of the preview, else the path.
    fn copy(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let row = match self.pane {
            PaneId::List => None,
            pane => self.preview_of(pane).read(cx).row_text(),
        };
        let Some(text) = row else {
            return self.copy_path(window, cx);
        };
        self.say(format!("Copied {text}"), window, cx);
        self.perform(Effect::Copy(text), window, cx);
    }

    /// Enter in a preview where no row and no page takes it.
    pub(super) fn open_shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let first = self.actions.first().cloned();
        if let (Some(action), Some(item)) = (first, self.target.clone()) {
            self.start(action, Some(item), window, cx);
        }
    }

    fn copy_path(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.many.is_empty() {
            let paths = self.many.iter();
            let paths = paths.filter_map(|item| item.path.clone().or_else(|| item.url.clone()));
            let paths = paths.collect::<Vec<_>>();
            if paths.is_empty() {
                return self.say("There are no paths to copy", window, cx);
            }
            self.say(format!("Copied {} paths", paths.len()), window, cx);
            return self.perform(Effect::Copy(paths.join("\n")), window, cx);
        }
        let text = self
            .target
            .as_ref()
            .and_then(|item| item.path.clone().or_else(|| item.url.clone()));
        match text {
            Some(text) => {
                let shown = self.host.world().show_path(&text);
                self.perform(Effect::Copy(text), window, cx);
                self.say(format!("Copied {shown}"), window, cx);
            }
            None => self.say("There is no path to copy", window, cx),
        }
    }

    fn open_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // A worktree has the page of its repo.
        let catalog = self.host.catalog();
        let item = self.about(cx);
        let mut at = item.and_then(|item| catalog.at(&item.id));
        while let Some(entry) = at.map(|at| &catalog.entries[at]) {
            if let Some(url) = &entry.item.url {
                return self.perform(Effect::OpenUrl(url.clone()), window, cx);
            }
            at = entry.parent;
        }
        self.say("It has no page", window, cx);
    }

    // --------------------------------------------------------------- marks

    fn with_item(
        &mut self,
        work: fn(&mut Self, &Item, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.about(cx) {
            Some(item) => work(self, &item, window, cx),
            None => self.say("Nothing is selected", window, cx),
        }
    }

    fn toggle_hidden(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        let hidden = self
            .host
            .catalog()
            .get(&item.id)
            .is_some_and(|entry| entry.hidden);
        match self.host.mark(&item.id, |mark| mark.hidden = Some(!hidden)) {
            Ok(()) if hidden => self.say(format!("{} shows again", item.name), window, cx),
            Ok(()) => self.say(
                format!("{} is hidden. A search still finds it.", item.name),
                window,
                cx,
            ),
            Err(problem) => self.trouble(problem, window, cx),
        }
    }

    // ------------------------------------------------------------ requests

    pub fn request(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        // Who waits for an answer hears that there is none.
        if self.quitting {
            return;
        }
        match request {
            Request::Show => self.show(window, cx),
            Request::Toggle if self.visible => self.dismiss(false, window, cx),
            Request::Toggle => self.show(window, cx),
            Request::Settings => {
                self.making = None;
                self.show(window, cx);
                self.command(Command::Settings, window, cx);
            }
            Request::Actions(path) => {
                self.making = None;
                self.show(window, cx);
                self.near(path, window, cx);
                self.show_actions(window, cx);
            }
            Request::Create { recipe, near } => {
                self.making = None;
                self.show(window, cx);
                self.near(near, window, cx);
                self.show_create_sheet(recipe.as_deref(), window, cx);
            }
            Request::Make { text, near, answer } => self.make(&text, near, answer, window, cx),
            Request::Pick { text, answer } => {
                // What is open belongs to something else. A run goes on.
                if self.making.take().is_some()
                    || matches!(self.overlay, Some(Overlay::Progress(_) | Overlay::Batch(_)))
                {
                    self.close(window, cx);
                }
                self.list.update(cx, |list, cx| {
                    list.deeds += 1;
                    if list.editing().is_some() {
                        list.commit_edit(window, cx);
                        list.cancel_edit(window, cx);
                    }
                });
                self.show(window, cx);
                self.focus(PaneId::List, window, cx);
                self.set_search(&text, window, cx);
                self.picking = Some(answer);
            }
            Request::Open { id, answer } => {
                let catalog = self.host.catalog();
                let item = catalog.get(&id).map(|entry| Arc::new(entry.item.clone()));
                let Some(item) = item else {
                    let problem = Problem::new(format!("There is no item {id}"));
                    return answer(Reply::Failed(problem));
                };
                let id = self.next_id();
                self.opening.insert(id, (Arc::clone(&item), answer));
                let send = self.news.clone();
                self.host.learn_then(&item, move || {
                    // Nobody waits when the window is gone.
                    let _ = send.send(News::Learned(id));
                });
                // A plugin can wait for macOS. Then what is known counts.
                cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(LEARNS).await;
                    let _ = this.update_in(cx, |this, window, cx| {
                        this.open_learned(id, window, cx);
                    });
                })
                .detach();
            }
            Request::Quit => self.quit(window, cx),
        }
    }

    /// Open what a shell asked for, as Enter does.
    pub(super) fn open_learned(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((item, answer)) = self.opening.remove(&id) else {
            return;
        };
        let Some(action) = self.host.actions(&item).into_iter().next() else {
            let problem = Problem::new(format!("Nothing can open {}", item.name));
            return answer(Reply::Failed(problem));
        };
        // It has something to ask, so the user must see it.
        if action.confirm.is_some() || !action.fields.is_empty() {
            if matches!(self.overlay, Some(Overlay::Form(_) | Overlay::Create(_))) {
                let problem = Problem::new(format!("Cannot open {}", item.name))
                    .because("Another form is open in navgator.");
                return answer(Reply::Failed(problem));
            }
            self.show(window, cx);
        }
        self.start(action, Some(item), window, cx);
        answer(Reply::Opened);
    }

    /// Select the item of a path from outside.
    fn near(&mut self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = path.filter(|path| !self.go_near(path, window, cx)) {
            self.say(format!("{path} is not in the list"), window, cx);
        }
    }

    /// Select the nearest folder of this path that is an item, if there is one.
    pub(super) fn go_near(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let catalog = self.host.catalog();
        let found = std::iter::successors(Some(path), |path| {
            path.rsplit_once('/').map(|(above, _)| above)
        })
        .map(ItemId::path)
        .find(|id| catalog.at(id).is_some());
        let there = found.is_some();
        if let Some(id) = found {
            self.go(id, window, cx);
            self.selected(window, cx);
        }
        there
    }
}
