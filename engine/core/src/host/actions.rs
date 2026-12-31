//! What can be done with an item, and doing it.

// spec: docs/specs/actions.md

use super::{Change, Host};
use crate::{
    item::Item,
    plugin::{Action, Cancel, Event, Info, Outcome, Outlook, Plugin, Step, Suggestion, Values},
    problem::Problem,
    user,
};
use std::sync::Arc;

impl Host {
    pub fn actions(&self, item: &Item) -> Vec<Action> {
        let all = self.all_actions(item).into_iter();
        all.filter(|(_, hidden)| !hidden).map(|(action, _)| action).collect()
    }

    /// All actions for an item, with whether the user hid each plugin action.
    pub fn all_actions(&self, item: &Item) -> Vec<(Action, bool)> {
        let config = self.config();
        let mut all = self.gather(|plugin| plugin.actions(item));
        // Without a folder, the same action of the item itself has nothing to open.
        let borrowed = self.borrowed(item, &all);
        all.retain(|own| !borrowed.iter().any(|one| one.is(own)));
        all.extend(borrowed);
        let actions = all.into_iter().map(|mut action| {
            let own = config.action_override(&action.plugin, &action.id);
            action.rank = own.and_then(|own| own.rank).unwrap_or(action.rank);
            (action, own.is_some_and(|own| own.hide))
        });
        let mut actions = actions.collect::<Vec<_>>();
        actions.sort_by_key(|(action, hidden)| (*hidden, -action.rank));
        actions
    }

    /// A pull request has no folder, but its worktree has one, and git can make
    /// it when it is missing. So whatever opens a folder also opens the pull
    /// request, and no plugin needs to know of another one.
    fn borrowed(&self, item: &Item, own: &[Action]) -> Vec<Action> {
        if item.path.is_some() || item.on.is_empty() {
            return Vec::new();
        }
        let openers = |item: &Item| {
            let mut all = self.gather(|plugin| plugin.actions(item));
            all.retain(|action| action.folder && action.fields.is_empty());
            all
        };
        let catalog = self.catalog();
        let home =
            item.home().and_then(|home| catalog.named(home)).map(|at| &catalog.entries[at].item);
        if let Some(home) = home.filter(|home| home.path.is_some()) {
            let on = |action| Action {
                on: Some(home.id.clone().into()),
                hint: format!("in {}", home.name),
                ..action
            };
            return openers(home).into_iter().map(on).collect();
        }
        let Some(giver) = own.iter().find(|action| action.gives) else {
            return Vec::new();
        };
        // Only whether it has a folder counts here, and not which one.
        let there = Item { path: Some("/".to_string()), ..item.clone() };
        let via = |action| Action {
            hint: giver.hint.clone(),
            via: Some(Box::new(giver.clone())),
            ..action
        };
        openers(&there).into_iter().map(via).collect()
    }

    pub fn creators(&self, near: Option<&Item>) -> Vec<Action> {
        self.gather(|plugin| plugin.creators(near))
    }

    /// What all plugins offer, each with its plugin, the best first.
    fn gather(&self, offers: impl Fn(&dyn Plugin) -> Vec<Action>) -> Vec<Action> {
        let mut all = Vec::new();
        for (info, plugin) in self.all_plugins().iter() {
            all.extend(offers(plugin.as_ref()).into_iter().map(|action| action.of(&info.id)));
        }
        all.sort_by_key(|action| -action.rank);
        all
    }

    /// The whole action behind one that only names its plugin, its id and some
    /// values, as in [`crate::plugin::Effect::Action`], and what it is for: the
    /// item that it names, else this one. `None` when no plugin offers it there.
    pub fn complete(
        &self,
        item: Option<Arc<Item>>,
        short: &Action,
    ) -> Option<(Action, Option<Arc<Item>>)> {
        let catalog = self.catalog();
        let on = short.on.as_ref().and_then(|on| catalog.named(on));
        let item = on.map(|on| Arc::new(catalog.entries[on].item.clone())).or(item);
        let near = item.as_deref();
        let here = near.map(|item| self.actions(item)).unwrap_or_default();
        let mut all = here.into_iter().chain(self.creators(near));
        let mut action = all.find(|action| action.is(short))?;
        for (key, value) in &short.values {
            match action.fields.iter_mut().find(|field| field.id == *key) {
                Some(field) => field.value.clone_from(value),
                None => action = action.value(key, value),
            }
        }
        Some((action, item))
    }

    /// Let the plugins look up what they do not know about the actions of this
    /// item. [`Change::Actions`] follows when that makes a difference.
    pub fn learn(self: &Arc<Self>, item: &Item) {
        self.learn_then(item, || {});
    }

    /// The same, and `done` once nobody looks any more.
    pub fn learn_then(self: &Arc<Self>, item: &Item, done: impl FnOnce() + Send + Sync + 'static) {
        // The last job that goes says so, also when it broke.
        struct Done<F: FnOnce()>(Option<F>);
        impl<F: FnOnce()> Drop for Done<F> {
            fn drop(&mut self) {
                if let Some(done) = self.0.take() {
                    done();
                }
            }
        }
        let done = Arc::new(Done(Some(done)));
        for look in self.all_plugins().iter().filter_map(|(_, plugin)| plugin.look(item)) {
            let (host, done) = (Arc::clone(self), Arc::clone(&done));
            let job = move || {
                if look() {
                    host.tell(&Change::Actions);
                }
                drop(done);
            };
            self.world.spawn(true, Box::new(job));
        }
    }

    /// Run an action. Only a [`crate::flow::Flow`] does, which knows what it has
    /// to ask before.
    pub(crate) fn run(
        self: &Arc<Self>,
        item: Option<&Item>,
        action: &Action,
        values: &Values,
        news: impl Fn(Event<Step>) + Send + Sync + 'static,
    ) -> Cancel {
        let mut all = action.values.clone();
        all.extend(values.clone());
        // An action of the host itself has no plugin.
        let plugin = if action.plugin.is_empty() { user::ID } else { &action.plugin };
        let mut item = item.cloned();
        if let Some(on) = &action.on {
            let catalog = self.catalog();
            let Some(at) = catalog.exactly(on) else {
                // What the user selected is something else, and so is the
                // folder above it.
                let gone = Problem::new(format!("{} did not run", action.label));
                news(Event::Done(Err(gone.because(format!("{} is not there now.", &**on)))));
                return Cancel::default();
            };
            item = Some(catalog.entries[at].item.clone());
        }
        let id = action.id.clone();
        let (host, own) = (Arc::clone(self), action.plugin.clone());
        let answer = move |event| {
            if let Event::Item(Step::Finished(Outcome { changed, .. })) = &event {
                if !changed.is_empty() {
                    let wants = |info: &Info| info.paths || info.id == own;
                    host.look(changed, false, |_, info| info.is_none_or(wants));
                }
            }
            news(event);
        };
        self.ask(plugin, "action", answer, move |plugin, sink| {
            // What was done is done, also when nobody waits for it any more.
            let sink = sink.counting(|step| matches!(step, Step::Finished(_)));
            plugin.run(item.as_ref(), &id, &all, sink);
        })
    }

    pub fn suggest(
        &self,
        item: Option<&Item>,
        action: &Action,
        field: &str,
        values: &Values,
        answer: impl Fn(Event<Vec<Suggestion>>) + Send + Sync + 'static,
    ) -> Cancel {
        let (item, id) = (item.cloned(), action.id.clone());
        let (field, values) = (field.to_string(), values.clone());
        self.ask(&action.plugin, "field", answer, move |plugin, sink| {
            plugin.suggest(item.as_ref(), &id, &field, &values, sink);
        })
    }

    pub fn outlook(&self, item: Option<&Item>, action: &Action, values: &Values) -> Outlook {
        let plugin = self.plugin(&action.plugin);
        plugin.map(|plugin| plugin.outlook(item, &action.id, values)).unwrap_or_default()
    }
}
