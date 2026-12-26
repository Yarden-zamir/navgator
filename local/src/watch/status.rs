//! Finds out which checkouts have changes, behind a list that is there.
//!
//! The rule:
//! - Look only when something says that the last answer is old: an edit that
//!   the watcher saw, or another time of HEAD, the index or the folder. A
//!   start of the app where nothing changed runs no git at all.
//! - First what the user or anyone changed in the last [`RECENT`], the newest
//!   first, with [`AT_ONCE`] looks at a time and a low priority.
//! - Then, once in the life of a checkout, the older ones: a single look
//!   every [`TRICKLE`], or right away when a search asks for `is:dirty`. The
//!   git preview of a selected checkout answers for it, too.
//! - A checkout where many files change waits between two looks, longer each
//!   time that the answer stays the same.
//! - A look that fails or takes too long changes nothing.

use crate::git::dirty::{self, Flags};
use navgator_core::{
    catalog::Catalog,
    host::Host,
    item::{flag, kind, Item},
    plugin::Cancel,
};
use std::{
    collections::HashMap,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex, Weak,
    },
    thread,
    time::{Duration, Instant},
};

const RECENT: i64 = 21 * 86_400;
const AT_ONCE: usize = 2;
const TRICKLE: Duration = Duration::from_secs(10);
/// The first list and the window come before this.
const START: Duration = Duration::from_secs(2);
/// Then look again what is most urgent.
const TURN: Duration = Duration::from_secs(3);
/// Between two changes of the list, and between two writes of the file.
const TELL: Duration = Duration::from_secs(3);
const SAVE: Duration = Duration::from_secs(30);
const SAVE_EVENT: Duration = Duration::from_secs(300);

/// The shortest and the longest wait before the next look at one checkout.
const SOON: Duration = Duration::from_secs(5);
/// One more edit rarely makes a dirty checkout clean.
const DIRTY: Duration = Duration::from_secs(60);
const LATE: Duration = Duration::from_secs(300);
const FAILED: Duration = Duration::from_secs(3_600);

/// When to look at one checkout again.
struct Pace {
    ended: Instant,
    gap: Duration,
    changed: Option<i64>,
}

impl Pace {
    fn next(&self, changed: Option<i64>) -> Instant {
        // Git itself changed something, which is more than one more edit.
        let gap = if self.changed == changed {
            self.gap
        } else {
            SOON
        };
        self.ended + gap
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Task {
    path: String,
    changed: Option<i64>,
}

/// What a look at the list says.
#[derive(Debug, Default)]
struct Plan {
    /// The most urgent first.
    now: Vec<Task>,
    /// Too old to matter much, and nobody ever looked.
    old: Vec<Task>,
    /// When the next one of `now` may run that has to wait.
    next: Option<Instant>,
    /// The list shows something else than what is known.
    wrong: Vec<(String, bool)>,
}

fn is_checkout(item: &Item) -> bool {
    let clone = || {
        item.facts
            .get("layout")
            .is_some_and(|layout| layout == "clone")
    };
    item.is(flag::LOCAL) && (item.kind == kind::WORKTREE || item.kind == kind::REPO && clone())
}

impl Plan {
    fn of(catalog: &Catalog, flags: &Flags, paces: &HashMap<String, Pace>, now: i64) -> Self {
        let (mut plan, mut soon) = (Self::default(), Vec::new());
        let (clock, all) = (Instant::now(), flags.wants_all());
        for item in catalog.entries.iter().map(|entry| &entry.item) {
            let Some(path) = item.path.as_ref().filter(|_| is_checkout(item)) else {
                continue;
            };
            let known = flags.get(path);
            if let Some(known) = &known {
                if known.dirty != item.is(flag::DIRTY) {
                    plan.wrong.push((path.clone(), known.dirty));
                }
                if known.changed == Some(item.changed.unwrap_or(0)) {
                    continue;
                }
            }
            let task = Task {
                path: path.clone(),
                changed: item.changed,
            };
            let recent = item.recent().unwrap_or(0);
            if known.is_none() && !all && now - recent > RECENT {
                if !paces.contains_key(path) {
                    plan.old.push(task);
                }
                continue;
            }
            match paces.get(path).map(|pace| pace.next(item.changed)) {
                Some(next) if next > clock => {
                    plan.next = Some(plan.next.map_or(next, |have| have.min(next)));
                }
                _ => soon.push((recent, task)),
            }
        }
        soon.sort_by_key(|(recent, _)| std::cmp::Reverse(*recent));
        plan.now = soon.into_iter().map(|(_, task)| task).collect();
        plan
    }
}

/// Wakes the thread, also when the host goes and drops its listeners.
struct Bell(&'static Flags);

impl Drop for Bell {
    fn drop(&mut self) {
        self.0.ring();
    }
}

pub(super) fn follow(host: &Arc<Host>) {
    let flags = dirty::flags();
    let bell = Bell(flags);
    // Each change of the list can bring a checkout with other files.
    host.on_change(move |_| bell.0.ring());
    let host = Arc::downgrade(host);
    thread::Builder::new()
        .name("navgator-status".to_string())
        .spawn(move || work(&host, flags))
        .expect("the system starts a thread");
}

fn work(host: &Weak<Host>, flags: &Flags) {
    thread::sleep(if cfg!(test) { Duration::ZERO } else { START });
    let mut paces = HashMap::new();
    let mut told = HashMap::<String, (bool, Instant)>::new();
    let start = Instant::now();
    let (mut next_tell, mut next_old) = (start, start);
    let (mut saved, mut saved_event) = (start, start);
    let mut rings = 0;
    loop {
        let plan = {
            let Some(host) = host.upgrade() else {
                flags.save(true);
                return;
            };
            let plan = Plan::of(&host.catalog(), flags, &paces, host.world().now());
            let clock = Instant::now();
            if clock >= next_tell {
                // Once is enough: a source that does not listen has a reason.
                let new = plan.wrong.iter().filter(|(path, dirty)| {
                    let have = told.get(path);
                    !have.is_some_and(|(have, at)| have == dirty && at.elapsed() < DIRTY)
                });
                let new = new.cloned().collect::<Vec<_>>();
                if !new.is_empty() {
                    next_tell = clock + TELL;
                    let paths = new.iter().map(|(path, _)| path.clone());
                    host.refresh(&paths.collect::<Vec<_>>());
                    told.extend(new.into_iter().map(|(path, dirty)| (path, (dirty, clock))));
                }
            }
            plan
        };
        let clock = Instant::now();
        if saved.elapsed() >= SAVE {
            let event = saved_event.elapsed() >= SAVE_EVENT;
            flags.save(event);
            saved = clock;
            if event {
                saved_event = clock;
            }
        }
        if !plan.now.is_empty() {
            look(&plan.now, flags, &mut paces, host);
            continue;
        }
        if plan.old.is_empty() {
            flags.has_all();
        } else if clock >= next_old {
            look(&plan.old[..1], flags, &mut paces, host);
            next_old = Instant::now() + TRICKLE;
            continue;
        }
        // Everything is known. Sleep until one of these is due.
        let times = [
            plan.next,
            (!plan.old.is_empty()).then_some(next_old),
            (!plan.wrong.is_empty()).then_some(next_tell.max(clock + TELL)),
            flags.is_unsaved().then_some(saved + SAVE),
            Some(clock + FAILED),
        ];
        let next = times.into_iter().flatten().min().unwrap_or(clock);
        rings = flags.wait(rings, next.saturating_duration_since(clock));
    }
}

/// Look at the first ones, and stop after a while: something more urgent can
/// have come.
fn look(tasks: &[Task], flags: &Flags, paces: &mut HashMap<String, Pace>, host: &Weak<Host>) {
    let end = Instant::now() + TURN;
    let next = AtomicUsize::new(0);
    let found = Mutex::new(Vec::new());
    let cancel = Cancel::default();
    thread::scope(|scope| {
        for _ in 0..AT_ONCE.min(tasks.len()) {
            scope.spawn(|| {
                while let Some(task) = tasks.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if host.strong_count() == 0 {
                        return;
                    }
                    let before = flags.is_dirty(&task.path);
                    let began = crate::files::paths::now();
                    flags.begin(&task.path);
                    let answer = dirty::look(Path::new(&task.path), &cancel);
                    if let Ok(dirty) = answer {
                        flags.learn(&task.path, dirty, task.changed, began);
                    } else {
                        // The answer is as old as before.
                        flags.still_old(&task.path);
                    }
                    let answer = answer.ok().map(|dirty| (dirty, dirty != before));
                    let mut found = found.lock().unwrap_or_else(|bad| bad.into_inner());
                    found.push((task.clone(), answer, Instant::now()));
                    if Instant::now() > end {
                        return;
                    }
                }
            });
        }
    });
    for (task, answer, ended) in found.into_inner().unwrap_or_else(|bad| bad.into_inner()) {
        let last = paces
            .get(&task.path)
            .filter(|pace| pace.changed == task.changed);
        let double = last.map(|pace| pace.gap * 2);
        let gap = match answer {
            None => double.unwrap_or(DIRTY).clamp(DIRTY, FAILED),
            Some((true, _)) => double.unwrap_or(DIRTY).clamp(DIRTY, LATE),
            Some((false, true)) => SOON,
            Some((false, false)) => double.unwrap_or(SOON).clamp(SOON, LATE),
        };
        let pace = Pace {
            ended,
            gap,
            changed: task.changed,
        };
        paces.insert(task.path, pace);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{
        catalog::{self, Marks},
        item::ItemId,
    };

    const NOW: i64 = 100 * 86_400;

    #[test]
    fn only_what_can_be_new_is_worth_a_look() {
        let item = |name: &str, word: &str, days: i64| {
            let mut item = Item::new(ItemId::new(name), word, name);
            item.path = Some(format!("/{name}"));
            item.changed = Some(NOW - days * 86_400);
            item.flags.insert(flag::LOCAL.to_string());
            item
        };
        let mut clone = item("clone", kind::REPO, 3);
        clone.facts.insert("layout".into(), "clone".into());
        let mut bare = item("bare", kind::REPO, 1);
        bare.facts.insert("layout".into(), "bare".into());
        let items = [
            clone,
            bare,
            item("folder", kind::FOLDER, 1),
            item("new", kind::WORKTREE, 1),
            item("known", kind::WORKTREE, 2),
            item("moved", kind::WORKTREE, 4),
            item("old", kind::WORKTREE, 50),
            item("edited", kind::WORKTREE, 60),
        ];
        let found = items.iter().map(|one| ("code", one));
        let catalog = catalog::build(found, &Marks::new(), &[], NOW);
        let flags = Flags::default();
        flags.learn("/known", true, items[4].changed, NOW);
        flags.learn("/moved", false, Some(5), NOW);
        flags.edited("/edited");
        let mut paces = HashMap::new();
        let names = |tasks: &[Task]| {
            let names = tasks.iter().map(|task| task.path.trim_start_matches('/'));
            names.map(str::to_string).collect::<Vec<_>>()
        };
        let plan = Plan::of(&catalog, &flags, &paces, NOW);
        assert_eq!(names(&plan.now), ["new", "clone", "moved", "edited"]);
        assert_eq!(names(&plan.old), ["old"]);
        assert_eq!(plan.wrong, [("/known".to_string(), true)]);

        // Just looked at, so it waits, unless git itself changed something.
        for (name, changed) in [("/new", items[3].changed), ("/moved", Some(5))] {
            let ended = Instant::now() - SOON;
            let gap = LATE;
            paces.insert(
                name.to_string(),
                Pace {
                    ended,
                    gap,
                    changed,
                },
            );
        }
        let plan = Plan::of(&catalog, &flags, &paces, NOW);
        assert_eq!(names(&plan.now), ["clone", "moved", "edited"]);
        assert!(plan.next.is_some());
        flags.want_all();
        let plan = Plan::of(&catalog, &flags, &paces, NOW);
        assert_eq!(names(&plan.now), ["clone", "moved", "old", "edited"]);
        assert!(plan.old.is_empty());
    }
}
