//! The panes: the list and the two rows of previews. What is selected, who has
//! the keyboard, and the search that goes beyond the lists.

use super::{runs::is_same, Job, Lead, Overlay, PaneId, Shell};
use crate::{
    list::{ListEvent, ListPane},
    preview::{PreviewEvent, PreviewPane},
};
use gpui::{App, Context, Entity, Focusable, Task, Window};
use navgator_core::{
    item::{Item, ItemId},
    plugin::{Action, Effect},
    query::{Query, Term, Test},
};
use std::{sync::Arc, time::Duration};

/// Wait this long for a scan to bring a new item.
const PATIENCE: Duration = Duration::from_secs(4);
/// Nobody reads the actions of a new selection and presses a key before that.
const SETTLED: Duration = Duration::from_millis(300);
/// Wait this long after the last letter.
const TYPED: Duration = Duration::from_millis(300);
/// So many results need no others from the sources.
const ENOUGH: usize = 8;
/// Fewer letters say too little for a search beyond the lists.
const SHORTEST: usize = 3;

impl Shell {
    pub(super) fn on_list(
        &mut self,
        _: &Entity<ListPane>,
        event: &ListEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ListEvent::Selected => self.selected(window, cx),
            ListEvent::Searched => self.search_beyond(cx),
            ListEvent::Open => self.open(window, cx),
            ListEvent::Part(id) => self.show_part(id, window, cx),
            ListEvent::Actions => self.show_actions(window, cx),
            ListEvent::Focus => self.focus(PaneId::List, window, cx),
            ListEvent::Menu(spot, place) => self.show_context(spot, Some(*place), window, cx),
        }
    }

    pub(super) fn on_preview(
        &mut self,
        from: &Entity<PreviewPane>,
        event: &PreviewEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let below = *from == self.below;
        match event {
            PreviewEvent::Focus => {
                let pane = if below { PaneId::Below } else { PaneId::Preview };
                self.focus(pane, window, cx);
            }
            PreviewEvent::Beyond(by) => {
                let (panes, at) = self.path(cx);
                let next = at.checked_add_signed(by.signum()).and_then(|at| panes.get(at));
                if let Some(next) = next {
                    self.focus(*next, window, cx);
                }
            }
            PreviewEvent::Moved(moved) => {
                if let Some(item) = from.read(cx).item.clone() {
                    self.set_toast(
                        format!("{} for", moved.what),
                        Lead::Moved(moved.clone(), item),
                        cx,
                    );
                }
            }
            PreviewEvent::Rows => {
                // What it offers is about the rows from before.
                self.toast.take_if(|toast| matches!(toast.lead, Lead::Moved(..)));
                let other = if below { &self.preview } else { &self.below };
                other.clone().update(cx, |other, cx| other.refresh_tabs(cx));
                cx.notify();
            }
            PreviewEvent::Menu(spot, place) => self.show_context(spot, Some(*place), window, cx),
            // Enter where no row and no page takes it.
            PreviewEvent::Open => {
                if let (Some(action), Some(_)) = (self.actions.first(), &self.target) {
                    self.start(Job::new(action.clone(), self.target.clone()), window, cx);
                }
            }
            PreviewEvent::Selected => self.selected(window, cx),
            PreviewEvent::Go(id) => self.go(id.clone(), window, cx),
            PreviewEvent::Url(url) => self.perform(Effect::OpenUrl(url.clone()), cx),
            PreviewEvent::Run(action, item) => {
                self.start(Job::new((**action).clone(), Some(Arc::clone(item))), window, cx);
            }
            PreviewEvent::Say(text) => self.say(text.clone(), cx),
            PreviewEvent::Trouble(problem, about) => {
                self.trouble_with(problem.clone(), about.clone(), cx);
            }
        }
    }

    // ----------------------------------------------------------- selection

    /// Select an item, also when the search hides it. One that a scan has yet to
    /// bring gets a few seconds.
    pub(super) fn go(&mut self, id: ItemId, window: &mut Window, cx: &mut Context<Self>) {
        self.set_search("", window, cx);
        self.list.update(cx, |list, cx| list.want(id.clone(), cx));
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(PATIENCE).await;
            let waits = this.update(cx, |this, cx| {
                if this.list.update(cx, |list, cx| list.give_up(&id, cx)) {
                    this.say("No source of the list brings it", cx);
                }
                let list = this.list.read(cx);
                list.waiting() == Some(&id) && list.item().is_none()
            });
            // It came, the user went on, or the window is gone.
            if !waits.unwrap_or(false) {
                return;
            }
        })
        .detach();
    }

    /// Another item is selected.
    pub(super) fn selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Its news comes first, because the actions are for what it is now.
        self.below.update(cx, |below, _| below.renew_pinned());
        let list = self.list.read(cx);
        let item = list.item().cloned().map(Arc::new);
        let (target, many) = match self.about_row(cx).or_else(|| self.about_pinned(cx)) {
            Some(pinned) => (Some(pinned), Vec::new()),
            None => (
                list.target().cloned().map(Arc::new),
                list.targets().into_iter().map(Arc::new).collect(),
            ),
        };
        if many != self.many {
            self.common = self.common_actions(&many);
            many.iter().for_each(|item| self.host.learn(item));
            self.many = many;
            self.settle_soon(cx);
        }
        if target != self.target {
            target.iter().for_each(|item| self.host.learn(item));
            self.settle_soon(cx);
            self.actions = target.as_ref().map(|item| self.host.actions(item)).unwrap_or_default();
            self.target.clone_from(&target);
            let actions = self.actions.clone();
            self.list.update(cx, |list, _| (list.actions, list.acting) = (actions, target));
        }
        for preview in self.previews() {
            preview.update(cx, |preview, cx| preview.show(item.clone(), window, cx));
        }
        cx.notify();
    }

    fn settle_soon(&mut self, cx: &Context<Self>) {
        self.settle = Some(cx.background_executor().timer(SETTLED));
    }

    /// A plugin knows more about an item now. Nothing moves away from under the
    /// hand of the user: what they saw already keeps its place.
    pub(super) fn more_actions(&mut self, cx: &mut Context<Self>) {
        let settled = self.settle.as_ref().is_some_and(Task::is_ready);
        let add = |have: &mut Vec<Action>, mut now: Vec<Action>| {
            if settled {
                now.retain(|one| !have.iter().any(|old| is_same(old, one)));
                have.append(&mut now);
            } else {
                *have = now;
            }
        };
        let common = self.common_actions(&self.many);
        add(&mut self.common, common);
        if let Some(target) = &self.target {
            add(&mut self.actions, self.host.actions(target));
            let actions = self.actions.clone();
            self.list.update(cx, |list, cx| {
                list.actions = actions;
                list.find_again(cx);
            });
        }
        self.refresh_action_menu(settled, cx);
    }

    pub(super) fn pinned<'a>(&self, cx: &'a App) -> Option<&'a Arc<Item>> {
        self.below.read(cx).pinned()
    }

    /// The pinned item, while the keyboard is in its preview. Commands are for
    /// it then and not for the selected one.
    pub(super) fn about_pinned(&self, cx: &App) -> Option<Arc<Item>> {
        self.pinned(cx).filter(|_| self.pane == PaneId::Below).cloned()
    }

    /// The item on the selected row of a preview, while the keyboard is there.
    /// It is as real as one in the list.
    pub(super) fn about_row(&self, cx: &App) -> Option<Arc<Item>> {
        let row = match self.pane {
            PaneId::List => None,
            pane => self.preview_of(pane).read(cx).row_item(),
        }?;
        // The catalog knows more about it, such as what the user said.
        let catalog = self.host.catalog();
        Some(catalog.get(&row.id).map_or(row, |entry| Arc::new(entry.item.clone())))
    }

    /// Go inside of what a part belongs to, and select the part.
    fn show_part(&mut self, id: &ItemId, window: &mut Window, cx: &mut Context<Self>) {
        let catalog = self.host.catalog();
        let above = catalog.get(id).and_then(|entry| entry.parent);
        let Some(above) = above.map(|at| catalog.entries[at].item.id.clone()) else { return };
        self.list.update(cx, |list, cx| {
            if list.step_inside(&above, window, cx) {
                list.choose(id, cx);
            }
        });
        self.focus(PaneId::List, window, cx);
    }

    /// Step into the item that the keyboard is on.
    pub(super) fn step_inside(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.about(cx) else { return };
        if self.list.update(cx, |list, cx| list.step_inside(&item.id, window, cx)) {
            self.focus(PaneId::List, window, cx);
        } else {
            self.say(format!("Nothing belongs to {}", item.name), cx);
        }
    }

    /// The item that a command is for.
    pub(super) fn about(&self, cx: &App) -> Option<Arc<Item>> {
        let selected = || self.list.read(cx).item().cloned().map(Arc::new);
        self.about_row(cx).or_else(|| self.about_pinned(cx)).or_else(selected)
    }

    // --------------------------------------------------------------- panes

    /// Both rows of previews.
    pub(super) fn previews(&self) -> [Entity<PreviewPane>; 2] {
        [self.preview.clone(), self.below.clone()]
    }

    /// The row of previews with this name, else the upper one.
    pub(super) fn preview_of(&self, pane: PaneId) -> &Entity<PreviewPane> {
        match pane {
            PaneId::Below => &self.below,
            _ => &self.preview,
        }
    }

    /// The lower row is on the screen.
    pub(super) fn has_below(&self, cx: &App) -> bool {
        self.below.read(cx).has_tabs()
    }

    /// All previews of the item are in the lower row.
    pub(super) fn skips_upper(&self, cx: &App) -> bool {
        self.has_below(cx) && self.preview.read(cx).is_bare()
    }

    /// The panes are one path: the list, the upper row, the lower row. Gives
    /// those that show, and the place of the one with the keyboard.
    pub(super) fn path(&self, cx: &App) -> (Vec<PaneId>, usize) {
        let shows = |pane: &PaneId| match pane {
            PaneId::List => true,
            PaneId::Preview => !self.skips_upper(cx),
            PaneId::Below => self.has_below(cx),
        };
        let all = [PaneId::List, PaneId::Preview, PaneId::Below];
        let all = all.into_iter().filter(shows).collect::<Vec<_>>();
        let at = all.iter().position(|pane| *pane == self.pane);
        (all, at.unwrap_or(0))
    }

    pub fn focus(&mut self, pane: PaneId, window: &mut Window, cx: &mut Context<Self>) {
        self.wide &= pane != PaneId::List;
        let here = |this: &Self, cx: &App| this.about_row(cx).or_else(|| this.about_pinned(cx));
        let before = here(self, cx);
        self.pane = match pane {
            PaneId::Preview if self.skips_upper(cx) => PaneId::Below,
            pane => pane,
        };
        if here(self, cx) != before {
            self.selected(window, cx);
        }
        self.mark_panes(cx);
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Each pane shows whether it has the keyboard. The settings lie beside the
    /// list, and then none of them has it.
    pub(super) fn mark_panes(&self, cx: &mut Context<Self>) {
        let free = !matches!(self.overlay, Some(Overlay::Settings(_)));
        let has = |pane: PaneId| free && self.pane == pane;
        self.list.update(cx, |list, cx| {
            if std::mem::replace(&mut list.focused, has(PaneId::List)) != list.focused {
                cx.notify();
            }
        });
        self.preview.update(cx, |view, cx| view.set_focused(has(PaneId::Preview), cx));
        self.below.update(cx, |view, cx| view.set_focused(has(PaneId::Below), cx));
    }

    /// Give the keyboard to the widget that the current state needs.
    pub(super) fn apply_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        let input = match &self.overlay {
            Some(Overlay::Settings(page)) => {
                return page.update(cx, |page, cx| page.focus(window, cx));
            }
            Some(overlay) => overlay.input(cx),
            None if self.pane == PaneId::List => {
                let list = self.list.read(cx);
                let editing = list.editing().map(|edit| &edit.input);
                Some(editing.unwrap_or(&list.search.read(cx).input).clone())
            }
            None => {
                let handle = self.preview_of(self.pane).focus_handle(cx);
                // It may be on something inside, such as a website.
                if !handle.contains_focused(window, cx) {
                    window.focus(&handle, cx);
                }
                return;
            }
        };
        match input {
            Some(input) => input.update(cx, |input, cx| input.focus(window, cx)),
            None => window.focus(&self.root, cx),
        }
    }

    /// A click on a button or on the page takes the keyboard from the field
    /// that should have it. Give it back once the click is done.
    pub(super) fn keep_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |this, window, cx| {
            if this.root.is_focused(window) {
                this.apply_focus(window, cx);
            }
        });
    }

    // ----------------------------------------------------------------- pin

    /// Keep the preview in the lower row while the user looks at other items.
    /// The upper row then has all previews, or some could not be compared.
    pub(super) fn pin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pinned(cx).is_some() {
            return self.unpin(window, cx);
        }
        let pane = if self.skips_upper(cx) { PaneId::Below } else { self.pane };
        let preview = self.preview_of(pane).read(cx);
        match (preview.item.clone(), preview.tab()) {
            (Some(item), Some(key)) => self.keep(item, key, window, cx),
            _ => self.say("There is no preview to keep", cx),
        }
    }

    pub(super) fn keep(
        &mut self,
        item: Arc<Item>,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.below.update(cx, |below, cx| below.pin(Some((item, key)), cx));
        self.preview.update(cx, |preview, cx| preview.set_whole(true, cx));
        self.focus(PaneId::List, window, cx);
    }

    pub(super) fn unpin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pinned(cx).is_none() {
            return;
        }
        let item = self.preview.read(cx).item.clone();
        self.below.update(cx, |below, cx| {
            below.pin(None, cx);
            // Its row starts over with the selected item.
            below.show(None, window, cx);
            below.show(item, window, cx);
        });
        self.preview.update(cx, |preview, cx| preview.set_whole(false, cx));
        self.selected(window, cx);
    }

    // -------------------------------------------------------------- search

    pub fn set_search(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| list.set_search(text, window, cx));
    }

    /// Ask the sources for more when the lists hold little that fits.
    pub(super) fn search_beyond(&mut self, cx: &mut Context<Self>) {
        let text = self.list.read(cx).ask.text.clone();
        if !self.visible {
            // What was found goes with the search. The rest waits for the user.
            if text.is_empty() {
                self.host.search("");
            }
            self.live_later = !text.is_empty();
            return;
        }
        let query = Query::parse(&text);
        let letters = query.words().collect::<Vec<_>>().join(" ").chars().count();
        // An owner is enough: the sources know what else they have.
        let owner =
            |term: &Term| !term.not && matches!(&term.test, Test::Says { key, .. } if key == "@");
        // So is a source: `in:emoji` shows all of them.
        let source =
            |term: &Term| !term.not && matches!(&term.test, Test::Says { key, .. } if key == "in:");
        let asks =
            letters >= SHORTEST || query.terms.iter().any(|term| owner(term) || source(term));
        // What a plugin looks up only now is a question of its own. The rest of
        // the words would lead others astray.
        let parts = query.terms.iter().map(|term| term.to_string());
        let changes = parts.into_iter().find(|part| self.host.is_on_request(part));
        self.live = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPED).await;
            let _ = this.update(cx, |this, cx| {
                let few = this.list.read(cx).found_here() < ENOUGH;
                let far = few || changes.is_some();
                let text = changes.or(asks.then_some(text)).unwrap_or_default();
                this.host.search_in(&text, far);
                this.list.update(cx, |list, cx| list.refresh(cx));
            });
        }));
    }

    /// Nobody waits for a search while the panel is away. The same one starts
    /// again when it shows.
    pub(super) fn stop_search(&mut self, cx: &mut Context<Self>) {
        let planned = self.live.take().is_some_and(|live| !live.is_ready());
        let runs = self.host.searching();
        if runs {
            self.host.search("");
            self.list.update(cx, |list, cx| list.refresh(cx));
        }
        self.live_later = planned || runs;
    }
}
