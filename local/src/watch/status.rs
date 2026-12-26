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
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex, Weak},
    thread,
    time::{Duration, Instant},
};

const RECENT: i64 = 21 * 86_400;
const AT_ONCE: usize = 2;
const TRICKLE: Duration = Duration::from_secs(10);
/// The first list and the window come before this.
const START: Duration = Duration::from_secs(2);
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
    fn of(
        catalog: &Catalog,
        flags: &Flags,
        paces: &HashMap<String, Pace>,
        busy: &HashSet<String>,
        now: i64,
    ) -> Self {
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
            if busy.contains(path) {
                continue;
            }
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
    let start = Instant::now() + if cfg!(test) { Duration::ZERO } else { START };
    let desk = Arc::new(Mutex::new(Desk::new(start)));
    // Each works for itself, so a repo that takes long holds up nobody.
    for number in 0..AT_ONCE {
        let (host, desk) = (Arc::downgrade(host), Arc::clone(&desk));
        thread::Builder::new()
            .name(format!("navgator-status-{number}"))
            .spawn(move || work(&host, flags, &desk))
            .expect("the system starts a thread");
    }
}

/// What the workers share.
struct Desk {
    paces: HashMap<String, Pace>,
    busy: HashSet<String>,
    /// What the host heard, and when.
    told: HashMap<String, (bool, Instant)>,
    next_tell: Instant,
    /// The next look at an old checkout.
    next_old: Instant,
    saved: Instant,
    saved_event: Instant,
}

/// What a worker does next.
enum Next {
    Look(Task),
    Wait(Duration),
}

impl Desk {
    fn new(start: Instant) -> Self {
        Self {
            paces: HashMap::new(),
            busy: HashSet::new(),
            told: HashMap::new(),
            next_tell: start,
            next_old: start,
            saved: start,
            saved_event: start,
        }
    }

    fn next(&mut self, host: &Arc<Host>, flags: &Flags) -> Next {
        let now = host.world().now();
        let plan = Plan::of(&host.catalog(), flags, &self.paces, &self.busy, now);
        self.tell(host, &plan);
        let clock = Instant::now();
        if clock.saturating_duration_since(self.saved) >= SAVE {
            let event = clock.saturating_duration_since(self.saved_event) >= SAVE_EVENT;
            flags.save(event);
            self.saved = clock;
            if event {
                self.saved_event = clock;
            }
        }
        let mut now = plan.now.into_iter();
        if let Some(task) = now.next() {
            return self.take(task);
        }
        let old = !plan.old.is_empty();
        if !old {
            flags.has_all();
        } else if clock >= self.next_old {
            self.next_old = clock + TRICKLE;
            return self.take(plan.old[0].clone());
        }
        // Everything is known. Sleep until one of these is due.
        let times = [
            plan.next,
            old.then_some(self.next_old),
            (!plan.wrong.is_empty()).then_some(self.next_tell.max(clock + TELL)),
            flags.is_unsaved().then_some(self.saved + SAVE),
            Some(clock + FAILED),
        ];
        let next = times.into_iter().flatten().min().unwrap_or(clock);
        Next::Wait(next.saturating_duration_since(clock))
    }

    fn take(&mut self, task: Task) -> Next {
        self.busy.insert(task.path.clone());
        Next::Look(task)
    }

    /// Let the sources look again at what the list shows wrong.
    fn tell(&mut self, host: &Arc<Host>, plan: &Plan) {
        let clock = Instant::now();
        if clock < self.next_tell {
            return;
        }
        // Once is enough: a source that does not listen has a reason.
        let new = plan.wrong.iter().filter(|(path, dirty)| {
            let have = self.told.get(path);
            !have.is_some_and(|(have, at)| have == dirty && at.elapsed() < DIRTY)
        });
        let new = new.cloned().collect::<Vec<_>>();
        if new.is_empty() {
            return;
        }
        self.next_tell = clock + TELL;
        let paths = new.iter().map(|(path, _)| path.clone());
        host.refresh(&paths.collect::<Vec<_>>());
        let new = new.into_iter();
        self.told
            .extend(new.map(|(path, dirty)| (path, (dirty, clock))));
    }

    /// `answer` has the flag and whether it is another one than before.
    fn put_back(&mut self, task: Task, answer: Option<(bool, bool)>) {
        self.busy.remove(&task.path);
        let last = self.paces.get(&task.path);
        let last = last.filter(|pace| pace.changed == task.changed);
        let double = last.map(|pace| pace.gap * 2);
        let gap = match answer {
            None => double.unwrap_or(DIRTY).clamp(DIRTY, FAILED),
            Some((true, _)) => double.unwrap_or(DIRTY).clamp(DIRTY, LATE),
            Some((false, true)) => SOON,
            Some((false, false)) => double.unwrap_or(SOON).clamp(SOON, LATE),
        };
        let pace = Pace {
            ended: Instant::now(),
            gap,
            changed: task.changed,
        };
        self.paces.insert(task.path, pace);
    }
}

fn work(host: &Weak<Host>, flags: &Flags, desk: &Mutex<Desk>) {
    // The start time says when the first look may be.
    let lock = || desk.lock().unwrap_or_else(|bad| bad.into_inner());
    thread::sleep(lock().next_tell.saturating_duration_since(Instant::now()));
    let mut rings = 0;
    loop {
        let next = match host.upgrade() {
            Some(host) => lock().next(&host, flags),
            None => return flags.save(true),
        };
        match next {
            Next::Look(task) => {
                let answer = look(&task, flags);
                lock().put_back(task, answer);
            }
            Next::Wait(limit) => rings = flags.wait(rings, limit),
        }
    }
}

fn look(task: &Task, flags: &Flags) -> Option<(bool, bool)> {
    let before = flags.is_dirty(&task.path);
    let began = crate::files::paths::now();
    flags.begin(&task.path);
    match dirty::look(Path::new(&task.path), &Cancel::default()) {
        Ok(dirty) => {
            flags.learn(&task.path, dirty, task.changed, began);
            Some((dirty, dirty != before))
        }
        Err(_) => {
            // The answer is as old as before.
            flags.still_old(&task.path);
            None
        }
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
        let mut busy = HashSet::new();
        let names = |tasks: &[Task]| {
            let names = tasks.iter().map(|task| task.path.trim_start_matches('/'));
            names.map(str::to_string).collect::<Vec<_>>()
        };
        let plan = Plan::of(&catalog, &flags, &paces, &busy, NOW);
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
        let plan = Plan::of(&catalog, &flags, &paces, &busy, NOW);
        assert_eq!(names(&plan.now), ["clone", "moved", "edited"]);
        assert!(plan.next.is_some());
        flags.want_all();
        let plan = Plan::of(&catalog, &flags, &paces, &busy, NOW);
        assert_eq!(names(&plan.now), ["clone", "moved", "old", "edited"]);
        assert!(plan.old.is_empty());
        busy.insert("/clone".to_string());
        let plan = Plan::of(&catalog, &flags, &paces, &busy, NOW);
        assert_eq!(
            names(&plan.now),
            ["moved", "old", "edited"],
            "one looks at it"
        );
    }
}
