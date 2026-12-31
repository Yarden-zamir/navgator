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

use super::super::is_checkout;
use crate::{
    git::dirty::{self, Flags},
    paths,
};
use navgator_core::{
    catalog::Catalog,
    plugin::{Base, Cancel},
    sync::Held,
};
use navgator_product::flag;
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{Arc, Mutex},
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
/// Before the list hears the same again, and after a look that failed.
const AGAIN: Duration = Duration::from_secs(60);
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
        let gap = if self.changed == changed { self.gap } else { SOON };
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
            let task = Task { path: path.clone(), changed: item.changed };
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

pub(super) fn follow(base: &Base, flags: &Arc<Flags>) {
    let start = Instant::now() + if cfg!(test) { Duration::ZERO } else { START };
    let desk = Arc::new(Mutex::new(Desk::new(start)));
    // Each works for itself, so a repo that takes long holds up nobody.
    for number in 0..AT_ONCE {
        let (base, flags, desk) = (base.clone(), Arc::clone(flags), Arc::clone(&desk));
        super::start(&format!("status-{number}"), move || work(&base, &flags, &desk));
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

    fn next(&mut self, base: &Base, flags: &Flags) -> Next {
        let plan = Plan::of(&base.catalog(), flags, &self.paces, &self.busy, paths::now());
        self.tell(base, &plan);
        let clock = Instant::now();
        // The start can be a time to come.
        let since = |time: Instant| clock.saturating_duration_since(time);
        if since(self.saved) >= SAVE {
            let event = since(self.saved_event) >= SAVE_EVENT;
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
    fn tell(&mut self, base: &Base, plan: &Plan) {
        let clock = Instant::now();
        if clock < self.next_tell {
            return;
        }
        // Once is enough: a source that does not listen has a reason.
        let new = plan.wrong.iter().filter(|(path, dirty)| {
            let have = self.told.get(path);
            !have.is_some_and(|(have, at)| have == dirty && at.elapsed() < AGAIN)
        });
        let new = new.cloned().collect::<Vec<_>>();
        if new.is_empty() {
            return;
        }
        self.next_tell = clock + TELL;
        let paths = new.iter().map(|(path, _)| path.clone());
        base.changed(&paths.collect::<Vec<_>>());
        self.told.extend(new.into_iter().map(|(path, dirty)| (path, (dirty, clock))));
    }

    /// `answer` has the flag and whether it is another one than before.
    fn put_back(&mut self, task: Task, answer: Option<(bool, bool)>) {
        self.busy.remove(&task.path);
        let last = self.paces.get(&task.path).filter(|pace| pace.changed == task.changed);
        let double = last.map(|pace| pace.gap * 2);
        let gap = match answer {
            None => double.unwrap_or(AGAIN).clamp(AGAIN, FAILED),
            Some((false, true)) => SOON,
            // Also when it is dirty: the first look can come while git still
            // writes the files of a new worktree. After that, one more edit
            // rarely makes it clean.
            Some(_) => double.unwrap_or(SOON).clamp(SOON, LATE),
        };
        let pace = Pace { ended: Instant::now(), gap, changed: task.changed };
        self.paces.insert(task.path, pace);
    }
}

fn work(base: &Base, flags: &Flags, desk: &Mutex<Desk>) {
    // The start time says when the first look may be.
    thread::sleep(desk.held().next_tell.saturating_duration_since(Instant::now()));
    let mut rings = 0;
    loop {
        if base.wanted().is_none() {
            return flags.save(true);
        }
        let next = desk.held().next(base, flags);
        match next {
            Next::Look(task) => {
                let answer = look(&task, flags);
                desk.held().put_back(task, answer);
            }
            Next::Wait(limit) => rings = flags.wait(rings, limit),
        }
    }
}

fn look(task: &Task, flags: &Flags) -> Option<(bool, bool)> {
    let before = flags.is_dirty(&task.path);
    let began = paths::now();
    flags.begin(&task.path);
    let Ok(dirty) = dirty::look(Path::new(&task.path), &Cancel::default()) else {
        flags.still_old(&task.path);
        return None;
    };
    flags.learn(&task.path, dirty, task.changed, began);
    Some((dirty, dirty != before))
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::{
        catalog::{self, Marks},
        item::{Item, ItemId},
    };
    use navgator_product::kind;

    const NOW: i64 = 100 * 86_400;

    // spec: docs/specs/freshness.md#7,8
    #[test]
    fn only_what_can_be_new_is_worth_a_look() {
        let items = [
            ("clone", kind::REPO, 3),
            ("bare", kind::REPO, 1),
            ("folder", kind::FOLDER, 1),
            ("new", kind::WORKTREE, 1),
            ("known", kind::WORKTREE, 2),
            ("moved", kind::WORKTREE, 4),
            ("old", kind::WORKTREE, 50),
            ("edited", kind::WORKTREE, 60),
        ];
        let changed = |days: i64| Some(NOW - days * 86_400);
        let items = items.map(|(name, kind, days)| Item {
            path: Some(format!("/{name}")),
            changed: changed(days),
            flags: [flag::LOCAL.to_string()].into(),
            facts: [("layout".to_string(), name.to_string())].into(),
            ..Item::new(ItemId::new(name), kind, name)
        });
        let found = items.iter().map(|one| ("code", one));
        let catalog = catalog::build(found, &Marks::new(), &[], NOW);
        let flags = Flags::default();
        flags.learn("/known", true, changed(2), NOW);
        flags.learn("/moved", false, Some(5), NOW);
        flags.edited("/edited");
        let mut paces = HashMap::new();
        let mut busy = HashSet::new();
        let look = |paces: &_, busy: &_| {
            let plan = Plan::of(&catalog, &flags, paces, busy, NOW);
            let names = |tasks: &[Task]| {
                tasks.iter().map(|task| &task.path[1..]).collect::<Vec<_>>().join(" ")
            };
            (names(&plan.now), names(&plan.old), plan)
        };
        let (now, old, plan) = look(&paces, &busy);
        assert_eq!((&*now, &*old), ("new clone moved edited", "old"));
        assert_eq!(plan.wrong, [("/known".to_string(), true)]);

        // Just looked at, so it waits, unless git itself changed something.
        for (name, changed) in [("/new", changed(1)), ("/moved", Some(5))] {
            let pace = Pace { ended: Instant::now() - SOON, gap: LATE, changed };
            paces.insert(name.to_string(), pace);
        }
        let (now, _, plan) = look(&paces, &busy);
        assert_eq!(now, "clone moved edited");
        assert!(plan.next.is_some());
        flags.want_all();
        let (now, old, _) = look(&paces, &busy);
        assert_eq!((&*now, &*old), ("clone moved old edited", ""));
        busy.insert("/clone".to_string());
        assert_eq!(look(&paces, &busy).0, "moved old edited", "one looks at it");
    }

    // spec: docs/specs/freshness.md#6
    #[test]
    fn a_first_answer_is_checked_soon() {
        let mut desk = Desk::new(Instant::now());
        let mut look = |answer| {
            desk.put_back(Task { path: "/tree".to_string(), changed: Some(NOW) }, answer);
            desk.paces["/tree"].gap
        };
        assert_eq!(look(Some((true, true))), SOON, "git can be in the middle of it");
        let gaps = [(); 8].map(|()| look(Some((true, false))));
        assert!(gaps.is_sorted() && gaps[0] > SOON && gaps[7] == LATE, "{gaps:?}");
        assert_eq!(look(Some((false, true))), SOON);
        assert!(look(None) >= AGAIN, "what fails is no hurry");
    }
}
