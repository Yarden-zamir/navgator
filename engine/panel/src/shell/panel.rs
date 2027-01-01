//! The panel comes and goes, says things, and answers what the rest of the
//! system asks.

// spec: docs/specs/panel.md

use super::{Answer, Caller, Failure, News, Opens, Overlay, PaneId, Request, Shell};
use crate::{
    platform,
    preview::rows::{instead, Moved},
};
use gpui::{Context, Task, Window};
use navgator_core::{
    command::{Bound, Command},
    config::Doing,
    flow::Job,
    host::layout::Level,
    item::{Item, ItemId},
    plugin::{Action, Outcome, APP},
    problem::Problem,
    remote::Reply,
};
use std::{iter::successors, sync::Arc, time::Duration};

/// A shell waits this long at most for what the plugins look up.
const LEARNS: Duration = Duration::from_secs(3);

/// Where a click on a message leads.
pub enum Lead {
    Nowhere,
    /// To the reason and the ways out.
    Problem(Failure),
    Item(ItemId),
    /// The rows of previews changed for some items, and these are the other
    /// choices.
    Moved(Moved, Arc<Item>),
    /// To the next step of an action that ended while the user was busy.
    Start(Job),
}

fn no_shortcut(why: &str) -> Problem {
    Problem::new("The shortcut does nothing").because(why)
}

impl Lead {
    pub(super) fn to(item: Option<ItemId>) -> Self {
        item.map_or(Self::Nowhere, Self::Item)
    }
}

pub struct Toast {
    pub text: String,
    pub lead: Lead,
    /// Takes it away.
    end: Option<Task<()>>,
}

impl Shell {
    // ---------------------------------------------------------- show, hide

    pub fn show(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let was_visible = std::mem::replace(&mut self.visible, true);
        self.host.show(true);
        cx.set_reduce_motion(platform::reduce_motion());
        platform::bring_up(self.config.app.input.as_deref(), window, cx);
        self.list.update(cx, |list, cx| list.resume(cx));
        // The hotkey itself holds a modifier; that one shows no keys.
        self.hold.start(window.modifiers());
        self.unhold(cx);
        self.apply_focus(window, cx);
        for preview in self.previews() {
            preview.update(cx, |preview, cx| preview.visible(true, cx));
        }
        if std::mem::take(&mut self.live_later) {
            self.search_beyond(cx);
        }
        // The watcher tells of changes on the disk.
        self.host.due();
        if !was_visible {
            self.end_toast(cx);
        }
        if self.host.asks_for_preset() {
            self.show_presets(window, cx);
        }
        cx.notify();
    }

    /// Hide the panel at once, and clear up behind it. `reset` starts the next
    /// time with an empty search.
    pub fn dismiss(&mut self, reset: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.visible {
            return;
        }
        self.visible = false;
        platform::hide(window);
        self.host.show(false);
        // The next time is another session, also when it looks the same.
        self.list.update(cx, |list, _| list.deeds += 1);
        self.stop_search(cx);
        self.stop_recording(cx);
        if let Some(page) = self.settings() {
            page.update(cx, |page, cx| page.keep_editor(cx));
        }
        // Without a choice, the shell that waits gets no path.
        self.caller = None;
        self.unhold(cx);
        for preview in self.previews() {
            preview.update(cx, |preview, cx| preview.visible(false, cx));
        }
        cx.notify();
        // Before the next request, but not in the middle of what asked for this:
        // a key can come from the field that gets emptied.
        cx.defer_in(window, move |this, window, cx| {
            if this.visible {
                return;
            }
            if reset {
                this.toast = None;
                this.unpin(window, cx);
                this.set_search("", window, cx);
                this.list.update(cx, |list, cx| list.to_top(cx));
                this.focus(PaneId::List, window, cx);
            }
            cx.notify();
            if platform::ALWAYS_THERE {
                this.show(window, cx);
            }
        });
    }

    /// Another window took the keyboard. The panel stays while it holds work
    /// that would be lost from sight.
    pub fn blurred(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.unhold(cx);
        self.stop_recording(cx);
        if !self.config.app.hide_on_blur {
            return;
        }
        // Such as an editor that the user started, and that has the keyboard
        // now. Its run ends when the user closes it.
        if matches!(self.overlay, Some(Overlay::Progress(id)) if self.is_performing(id)) {
            self.close(window, cx);
        }
        let work = self.overlay.as_ref().is_some_and(Overlay::is_work);
        if !work && self.list.read(cx).editing().is_none() {
            self.dismiss(false, window, cx);
        }
    }

    // ------------------------------------------------------------ messages

    pub fn say(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.set_toast(text.into(), Lead::Nowhere, cx);
    }

    /// Something in the background failed that is about no item.
    pub fn trouble(&mut self, problem: Problem, cx: &mut Context<Self>) {
        self.trouble_with(problem, None, cx);
    }

    /// Something failed for this item.
    pub(super) fn trouble_with(
        &mut self,
        problem: Problem,
        item: Option<Arc<Item>>,
        cx: &mut Context<Self>,
    ) {
        self.fail(Failure { problem, item, again: Vec::new(), together: false }, cx);
    }

    pub(super) fn fail(&mut self, failure: Failure, cx: &mut Context<Self>) {
        self.set_toast(failure.problem.title.clone(), Lead::Problem(failure), cx);
    }

    pub(super) fn set_toast(&mut self, text: String, lead: Lead, cx: &mut Context<Self>) {
        self.toast = Some(Toast { text, lead, end: None });
        cx.notify();
        // Nobody reads it while the panel is away. `show` starts its time.
        if self.visible {
            self.end_toast(cx);
        }
    }

    fn end_toast(&mut self, cx: &mut Context<Self>) {
        let Some(toast) = &mut self.toast else { return };
        let seconds = if matches!(toast.lead, Lead::Nowhere) { 3 } else { 10 };
        toast.end = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(seconds)).await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        }));
    }

    /// Go to what the message is about.
    pub fn read_toast(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Nothing that the user works on goes away for it.
        if self.overlay.is_some() && !matches!(self.overlay, Some(Overlay::Settings(_))) {
            return;
        }
        match self.toast.take().map(|toast| toast.lead) {
            Some(Lead::Problem(failure)) => {
                self.show_overlay(Overlay::Problem(failure), window, cx);
            }
            Some(Lead::Item(id)) => {
                if self.overlay.is_some() {
                    self.close(window, cx);
                }
                self.focus(PaneId::List, window, cx);
                self.go(id, window, cx);
            }
            Some(Lead::Start(job)) => self.start(job, window, cx),
            Some(Lead::Moved(..) | Lead::Nowhere) | None => {}
        }
        cx.notify();
    }

    /// The user says for which items the change of the rows is.
    pub fn move_for(&mut self, level: &Level, name: &str, cx: &mut Context<Self>) {
        let Some(Lead::Moved(moved, item)) = self.toast.take().map(|toast| toast.lead) else {
            return;
        };
        if *level != moved.level && !self.check(instead(&self.host, &item, &moved, level), cx) {
            return;
        }
        self.say(format!("It holds for: {name}"), cx);
        for preview in self.previews() {
            preview.update(cx, |preview, cx| preview.refresh_tabs(cx));
        }
    }

    // ------------------------------------------------------------ requests

    pub fn request(&mut self, request: Request, window: &mut Window, cx: &mut Context<Self>) {
        // Who waits for an answer hears that there is none.
        if self.quitting {
            return;
        }
        if matches!(request, Request::Settings | Request::Actions(_) | Request::Create { .. }) {
            self.no_make();
            self.show(window, cx);
        }
        match request {
            Request::Toggle if self.visible => self.dismiss(false, window, cx),
            Request::Show | Request::Toggle => self.show(window, cx),
            Request::Search(text) => self.jump(&text, window, cx),
            Request::Do(doing) => self.do_shortcut(&doing, window, cx),
            Request::Press(keys) => {
                self.check(platform::press(&keys), cx);
            }
            Request::Settings => self.command(Command::Settings, window, cx),
            Request::Actions(path) => {
                self.near(path, window, cx);
                self.show_actions(window, cx);
            }
            Request::Create { recipe, near } => {
                self.near(near, window, cx);
                self.show_create_sheet(recipe.as_deref(), window, cx);
            }
            Request::Make { text, near, answer } => self.make(&text, near, answer, window, cx),
            Request::Pick { text, answer } => {
                // What is open belongs to something else. A run goes on.
                if self.no_make() || matches!(self.overlay, Some(Overlay::Progress(_))) {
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
                self.caller = Some(Caller::Pick(answer));
            }
            Request::Open { id, answer } => self.open_from_outside(&id, answer, window, cx),
            Request::Quit => self.quit(window, cx),
        }
    }

    /// A key from everywhere. What it starts needs no panel, unless it asks.
    fn do_shortcut(&mut self, doing: &Doing, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = self.host.catalog();
        let id = doing.on.as_deref().map(ItemId::new);
        let item = id.as_ref().and_then(|id| catalog.get(id)).map(|entry| entry.item.clone());
        if id.is_some() && item.is_none() {
            let what = format!("{} is not there now", doing.on.clone().unwrap_or_default());
            return self.trouble(no_shortcut(&what), cx);
        }
        self.do_known(doing, item.map(Arc::new), false, window, cx);
    }

    /// `looked` says that the plugins know all there is.
    fn do_known(
        &mut self,
        doing: &Doing,
        item: Option<Arc<Item>>,
        looked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = match Bound::from(doing.run.as_str()) {
            Bound::Command(command) => Some(Action::command(command)),
            Bound::Action(name) => {
                let near = item.as_deref();
                let mut all = near.map(|item| self.host.actions(item)).unwrap_or_default();
                all.extend(self.host.creators(near));
                name.find(&all).cloned()
            }
            Bound::Off => None,
        };
        let job = match (action, item) {
            (Some(action), item) => Job::new(action, item),
            // Such as the script of a project that nobody looked at yet.
            (None, Some(item)) if !looked => {
                return self.look_first(item, Opens::Named(doing.clone()), window, cx);
            }
            (None, _) => {
                let why = format!("Nothing offers {} for it", doing.run);
                return self.trouble(no_shortcut(&why), cx);
            }
        };
        if job.action.plugin == APP || self.asks(&job) {
            self.show(window, cx);
        }
        self.start(job, window, cx);
    }

    /// Show the panel with this search. The same key again hides it.
    pub(super) fn jump(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        // A form or a run goes on, and keeps the panel.
        if self.overlay.is_some() {
            return self.show(window, cx);
        }
        // With a space, the filter is finished and becomes a chip.
        let text = format!("{} ", text.trim());
        let same = self.list.read(cx).ask.text.trim() == text.trim();
        if self.visible && same {
            return self.dismiss(true, window, cx);
        }
        self.no_make();
        self.show(window, cx);
        self.focus(PaneId::List, window, cx);
        self.set_search(&text, window, cx);
        self.list.update(cx, |list, cx| list.to_top(cx));
    }

    /// Open an item as Enter does, once the plugins know what they can do with
    /// it.
    fn open_from_outside(
        &mut self,
        id: &ItemId,
        answer: Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let catalog = self.host.catalog();
        let Some(entry) = catalog.get(id) else {
            return answer(Reply::Failed(Problem::new(format!("There is no item {id}"))));
        };
        let item = Arc::new(entry.item.clone());
        self.look_first(item, Opens::First(answer), window, cx);
    }

    /// Let the plugins look at an item, then go on with it.
    fn look_first(
        &mut self,
        item: Arc<Item>,
        opens: Opens,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.next_id();
        self.opening.insert(id, (Arc::clone(&item), opens));
        let send = self.news.clone();
        self.host.learn_then(&item, move || {
            // Nobody waits when the window is gone.
            let _ = send.send(News::Learned(id));
        });
        // A plugin can wait for macOS. Then what is known counts.
        self.later(LEARNS, window, cx, move |this, window, cx| this.open_learned(id, window, cx))
            .detach();
    }

    pub(super) fn open_learned(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some((item, opens)) = self.opening.remove(&id) else { return };
        let answer = match opens {
            Opens::First(answer) => answer,
            Opens::Named(doing) => return self.do_known(&doing, Some(item), true, window, cx),
        };
        let Some(action) = self.host.actions(&item).into_iter().next() else {
            let problem = Problem::new(format!("Nothing can open {}", item.name));
            return answer(Reply::Failed(problem));
        };
        let job = Job::new(action, Some(item));
        if self.asks(&job) {
            if self.form().is_some() {
                let problem = Problem::new(format!("Cannot open {}", job.name()))
                    .because("Another form is open.");
                return answer(Reply::Failed(problem));
            }
            self.show(window, cx);
        }
        self.start(job, window, cx);
        answer(Reply::Opened);
    }

    /// Select the item of a path from outside.
    fn near(&mut self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = path.filter(|path| !self.go_near(path, window, cx)) {
            self.say(format!("{path} is not in the list"), cx);
        }
    }

    /// Select the nearest folder of this path that is an item, if there is one.
    fn go_near(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let catalog = self.host.catalog();
        let mut folders = successors(Some(path), |path| Some(path.rsplit_once('/')?.0));
        let found = folders.find(|path| catalog.at(&ItemId::path(path)).is_some());
        if let Some(path) = found {
            self.go(ItemId::path(path), window, cx);
            self.selected(window, cx);
        }
        found.is_some()
    }

    // ---------------------------------------------------- a shell that waits

    pub(super) fn is_picking(&self) -> bool {
        matches!(self.caller, Some(Caller::Pick(_)))
    }

    /// The shell with this number still waits for what is made.
    pub(super) fn is_making(&self, number: Option<u64>) -> bool {
        matches!(self.caller, Some(Caller::Make(waits, _)) if Some(waits) == number)
    }

    /// Nothing gets made. `false` when no shell waited for that.
    fn no_make(&mut self) -> bool {
        self.caller.take_if(|caller| matches!(caller, Caller::Make(..))).is_some()
    }

    /// The user closed the dialog.
    pub(super) fn stop_making(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.no_make() {
            self.dismiss(true, window, cx);
        }
    }

    /// `create` on the command line: open the sheet for a shell that waits for the path.
    fn make(
        &mut self,
        text: &str,
        near: Option<String>,
        answer: Answer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.overlay.is_some() {
            self.close(window, cx);
        }
        self.show(window, cx);
        let known = near.is_some_and(|path| self.go_near(&path, window, cx));
        // Another project that happens to be selected has nothing to do with it.
        let item = self.list.read(cx).item().filter(|_| known).cloned();
        self.create_sheet_near(item.map(Arc::new), None, window, cx);
        let number = self.next_id();
        let Some(form) = self.form() else {
            answer(Reply::Failed(Problem::new("There is nothing to create")));
            return self.dismiss(true, window, cx);
        };
        form.job.caller = Some(number);
        if !text.is_empty() {
            form.fields.set_text(0, text, window, cx);
            self.form_changed(cx);
        }
        self.caller = Some(Caller::Make(number, answer));
    }

    /// It is there: tell the shell where, and leave.
    pub(super) fn made(&mut self, outcome: Outcome, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = self.host.catalog();
        let path = outcome.select.as_ref().and_then(|id| {
            let known = || catalog.get(id)?.item.path.clone();
            id.on_disk().map(str::to_string).or_else(known)
        });
        let reply = path.map(Reply::Made).unwrap_or_else(|| {
            let said = Some(outcome.say).filter(|say| !say.is_empty());
            let problem = Problem::new(said.unwrap_or_else(|| "It is done".to_string()));
            Reply::Failed(problem.because("It has no folder to go to."))
        });
        self.answer_make(reply, window, cx);
    }

    pub(super) fn answer_make(
        &mut self,
        reply: Reply,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Caller::Make(_, answer)) = self.caller.take() {
            answer(reply);
        }
        self.dismiss(true, window, cx);
    }
}
