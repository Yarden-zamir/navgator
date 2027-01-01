//! What takes longer than a frame to find out. The page shows what it knew last
//! and asks again behind it. It outlives the page, so the next one opens with it.

// spec: docs/specs/settings.md

use super::{Editor, Page};
use gpui::{Context, Entity, SharedString};
use navgator_core::{
    catalog::Catalog,
    config::{Config, Rule},
    host::Brings,
    list::{self, Matches, Suggested},
};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{Arc, Weak},
};

/// Rules can ask for the age of an item, so a count gets old by itself.
const OLD: i64 = 60;

pub type AllBrings = Rc<BTreeMap<String, Brings>>;

#[derive(Default)]
pub struct Known {
    /// What the user folded and unfolded.
    pub folds: BTreeMap<SharedString, bool>,
    /// By the id of the plugin.
    pub brings: AllBrings,
    pub counts: Counts,
    /// The open form, and those that have something which is not saved.
    pub forms: Vec<Entity<Editor>>,
}

pub type Shared = Rc<RefCell<Known>>;

/// How many items each rule finds, and what else could be a rule.
#[derive(Default)]
pub struct Counts {
    /// What was counted. Weak: an old list must not stay in memory for it.
    catalog: Weak<Catalog>,
    rules: Vec<Rule>,
    at: i64,
    /// By the search of the rule.
    pub found: BTreeMap<Arc<str>, Matches>,
    pub ideas: Vec<Suggested>,
}

impl Counts {
    fn of(catalog: &Arc<Catalog>, rules: &[Rule], ideas: &[(&str, &str)], at: i64) -> Self {
        let found = rules.iter().map(|rule| {
            (Arc::clone(rule.when.text()), list::rule_matches(catalog, &rule.when, at, 3))
        });
        Self {
            catalog: Arc::downgrade(catalog),
            rules: rules.to_vec(),
            at,
            found: found.collect(),
            ideas: list::suggest_rules(catalog, rules, ideas, at),
        }
    }

    fn holds(&self, catalog: &Arc<Catalog>, rules: &[Rule], now: i64) -> bool {
        std::ptr::eq(self.catalog.as_ptr(), Arc::as_ptr(catalog))
            && self.rules == rules
            && now - self.at < OLD
    }
}

/// Which questions are open. One of each kind at a time, however often the
/// answer gets old meanwhile.
#[derive(Default)]
pub struct Asked {
    plugins: bool,
    rules: bool,
    /// What the plugins said is true still.
    heard: bool,
}

impl Asked {
    pub fn plugins_changed(&mut self) {
        self.heard = false;
    }

    /// Nobody knows yet what the plugins bring.
    pub fn waits_for_plugins(&self) -> bool {
        self.plugins
    }
}

impl Page {
    pub(super) fn brings(&self) -> AllBrings {
        Rc::clone(&self.known.borrow().brings)
    }

    /// The plugins answer from memory, but there are many questions. Ask them
    /// when the user wants to see it.
    pub(super) fn look_what_plugins_bring(&mut self) {
        if self.asked.plugins || self.asked.heard {
            return;
        }
        (self.asked.plugins, self.asked.heard) = (true, true);
        let (host, later) = (Arc::clone(&self.host), self.later.clone());
        let job = move || {
            host.learn_samples();
            let brings = host.brings();
            later.run(move |page, cx: &mut Context<Self>| {
                page.known.borrow_mut().brings = Rc::new(brings);
                page.asked.plugins = false;
                page.refresh(cx);
            });
        };
        self.host.world().spawn(true, Box::new(job));
    }

    /// Count again when the list or the rules are others by now.
    pub(super) fn count_rules(&mut self, catalog: &Arc<Catalog>, config: &Config) {
        let world = Arc::clone(self.host.world());
        let now = world.now();
        if self.asked.rules || self.known.borrow().counts.holds(catalog, &config.rules, now) {
            return;
        }
        self.asked.rules = true;
        let (catalog, rules) = (Arc::clone(catalog), config.rules.clone());
        let (ideas, later) = (world.product().ideas, self.later.clone());
        let job = move || {
            let counts = Counts::of(&catalog, &rules, ideas, now);
            later.run(move |page, cx: &mut Context<Self>| {
                page.known.borrow_mut().counts = counts;
                page.asked.rules = false;
                page.refresh(cx);
            });
        };
        world.spawn(true, Box::new(job));
    }
}
