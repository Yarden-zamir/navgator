//! What can be done with an item, and doing it.

use super::{Change, Host};
use crate::{
    item::Item,
    plugin::{Action, Cancel, Event, Outlook, Plugin, Sink, Step, Suggestion, Values},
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
        let actions = self.gather(|plugin| plugin.actions(item)).into_iter().map(|mut action| {
            let own = config.action_override(&action.plugin, &action.id);
            action.rank = own.and_then(|own| own.rank).unwrap_or(action.rank);
            (action, own.is_some_and(|own| own.hide))
        });
        let mut actions = actions.collect::<Vec<_>>();
        actions.sort_by_key(|(action, hidden)| (*hidden, -action.rank));
        actions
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
    /// values, as in [`crate::plugin::Effect::Action`]. `None` when no plugin
    /// offers it here.
    pub fn complete(&self, item: Option<&Item>, short: &Action) -> Option<Action> {
        let here = item.map(|item| self.actions(item)).unwrap_or_default();
        let mut all = here.into_iter().chain(self.creators(item));
        let mut action =
            all.find(|action| (&action.plugin, &action.id) == (&short.plugin, &short.id))?;
        for (key, value) in &short.values {
            match action.fields.iter_mut().find(|field| field.id == *key) {
                Some(field) => field.value.clone_from(value),
                None => action = action.value(key, value),
            }
        }
        Some(action)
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

    /// Run an action. The front end performs the effect of its outcome.
    pub fn run(
        self: &Arc<Self>,
        item: Option<&Item>,
        action: &Action,
        values: &Values,
        news: impl Fn(Event<Step>) + Send + Sync + 'static,
    ) -> Cancel {
        let cancel = Cancel::default();
        let host = Arc::clone(self);
        let own = action.plugin.clone();
        let sink = Sink::new(cancel.clone(), move |event| {
            if let Event::Item(Step::Finished(outcome)) = &event {
                if !outcome.changed.is_empty() {
                    host.look(&outcome.changed, false, |_, info| {
                        info.is_none_or(|info| info.paths || info.id == own)
                    });
                }
            }
            news(event);
        })
        .counting(|step| matches!(step, Step::Finished(_)));
        let mut all = action.values.clone();
        all.extend(values.clone());
        // An action of the host itself has no plugin.
        let plugin = if action.plugin.is_empty() { user::ID } else { &action.plugin };
        let (item, id) = (item.cloned(), action.id.clone());
        let missing = "The plugin of this action is gone";
        self.ask(plugin, missing, true, sink, move |plugin, sink| {
            plugin.run(item.as_ref(), &id, &all, sink);
        });
        cancel
    }

    pub fn suggest(
        &self,
        item: Option<&Item>,
        action: &Action,
        field: &str,
        values: &Values,
        answer: impl Fn(Event<Vec<Suggestion>>) + Send + Sync + 'static,
    ) -> Cancel {
        let cancel = Cancel::default();
        let sink = Sink::new(cancel.clone(), answer);
        let (item, id) = (item.cloned(), action.id.clone());
        let (field, values) = (field.to_string(), values.clone());
        let missing = "The plugin of this field is gone";
        self.ask(&action.plugin, missing, true, sink, move |plugin, sink| {
            plugin.suggest(item.as_ref(), &id, &field, &values, sink);
        });
        cancel
    }

    pub fn outlook(&self, item: Option<&Item>, action: &Action, values: &Values) -> Outlook {
        let plugin = self.plugin(&action.plugin);
        plugin.map(|plugin| plugin.outlook(item, &action.id, values)).unwrap_or_default()
    }
}
