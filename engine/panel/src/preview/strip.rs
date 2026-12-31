//! The tabs of one item: which ones show, in which order, and which one the
//! user looks at. It draws nothing and loads nothing.

use navgator_core::{
    doc::{Block, Doc},
    host::{Preview, TabOf},
    item::Site,
    plugin::Cancel,
    problem::Problem,
};
use std::sync::Arc;

#[derive(Default)]
pub enum Phase {
    /// Nobody asked for it yet, or the panel went away meanwhile.
    #[default]
    Waiting,
    Loading(Look),
    Done,
    Failed(Problem),
}

/// A load that runs. It stops when nobody has it any more.
pub struct Look {
    /// Late answers of an old one have another number.
    turn: u64,
    cancel: Cancel,
    /// It brought something.
    came: bool,
}

impl Drop for Look {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[derive(Default)]
pub struct Slot {
    pub of: TabOf,
    pub key: String,
    pub doc: Option<Arc<Doc>>,
    /// The document is of this load and not from the last time.
    pub fresh: bool,
    pub phase: Phase,
    /// The user looked at it since the item was selected.
    pub opened: bool,
    /// It became ready while the user looked at another tab.
    pub news: bool,
    /// Its place among those that moved to the front.
    front: Option<usize>,
}

impl Slot {
    fn new(of: TabOf) -> Self {
        Self { key: of.key(), of, ..Self::default() }
    }

    pub fn is_waiting(&self) -> bool {
        matches!(self.phase, Phase::Waiting)
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.phase, Phase::Loading(_))
    }

    pub fn is_done(&self) -> bool {
        matches!(self.phase, Phase::Done)
    }

    pub fn load(&mut self, turn: u64, cancel: Cancel) {
        self.phase = Phase::Loading(Look { turn, cancel, came: false });
        self.opened = true;
    }

    /// Take what the load with this number says. `false` when it is an old one.
    pub fn take(&mut self, turn: u64, answer: Preview) -> bool {
        let Phase::Loading(look) = &mut self.phase else { return false };
        if look.turn != turn {
            return false;
        }
        match answer {
            // What is on the screen is as new as what is known.
            Preview::Doc { fresh: false, .. } if self.fresh => {}
            Preview::Doc { doc, fresh } => {
                self.doc = Some(doc);
                self.fresh = fresh;
                look.came |= fresh;
            }
            Preview::Done(Ok(())) => {
                // Nothing came, so what was known is not true any more.
                if !look.came {
                    self.doc = None;
                }
                self.fresh = true;
                self.phase = Phase::Done;
            }
            Preview::Done(Err(problem)) => self.phase = Phase::Failed(problem),
        }
        true
    }

    pub fn site(&self) -> Option<&Site> {
        let mut blocks = self.doc.as_ref()?.blocks.iter();
        blocks.find_map(|block| match block {
            Block::Site(site) => Some(site),
            _ => None,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.doc.as_ref().is_none_or(|doc| doc.blocks.is_empty())
    }

    /// A tab that may have nothing hides until it has something. A website of
    /// the last time says nothing about now: its server may be gone.
    fn shows(&self) -> bool {
        !self.of.tab.maybe || (!self.is_empty() && (self.fresh || self.site().is_none()))
    }
}

#[derive(Default)]
pub struct Strip {
    slots: Vec<Slot>,
    active: Option<String>,
    /// The user wants this one as soon as it shows.
    wish: Option<String>,
    /// The user chose a tab, so nothing moves by itself any more.
    pub touched: bool,
}

impl Strip {
    pub fn new(tabs: Vec<TabOf>) -> Self {
        Self { slots: tabs.into_iter().map(Slot::new).collect(), ..Self::default() }
    }

    /// The same item has other tabs now. What is known about a tab stays.
    pub fn update(&mut self, tabs: Vec<TabOf>) {
        self.change(|strip| {
            let mut old = std::mem::take(&mut strip.slots);
            strip.slots = tabs
                .into_iter()
                .map(|of| match old.iter().position(|slot| slot.key == of.key()) {
                    Some(at) => {
                        let slot = old.remove(at);
                        // Where the user put it counts more than the front.
                        let front = slot.front.filter(|_| !of.fixed);
                        Slot { of, front, ..slot }
                    }
                    None => Slot::new(of),
                })
                .collect();
        });
    }

    pub fn slots(&self) -> &[Slot] {
        &self.slots
    }

    /// The keys of those that it holds for.
    pub fn keys(&self, is: impl Fn(&Slot) -> bool) -> Vec<String> {
        self.slots.iter().filter(|slot| is(slot)).map(|slot| slot.key.clone()).collect()
    }

    pub fn slot(&self, key: &str) -> Option<&Slot> {
        self.slots.iter().find(|slot| slot.key == key)
    }

    /// What the user sees, in order.
    pub fn visible(&self) -> Vec<&Slot> {
        let mut shown = self.slots.iter().filter(|slot| slot.shows()).collect::<Vec<_>>();
        // The sort is stable, so the rest keeps the order of the host.
        shown.sort_by_key(|slot| slot.front.unwrap_or(usize::MAX));
        shown
    }

    pub fn active(&self) -> Option<&Slot> {
        self.slot(self.active.as_deref()?)
    }

    pub fn at(&self) -> usize {
        self.place(self.active.as_ref()).unwrap_or(0)
    }

    /// Its place among those that the user sees.
    fn place(&self, key: Option<&String>) -> Option<usize> {
        self.visible().iter().position(|slot| Some(&slot.key) == key)
    }

    /// Change a tab, then look again at which ones show. The selected tab stays
    /// selected as long as it is there; then its neighbor follows.
    fn change(&mut self, change: impl FnOnce(&mut Self)) {
        let at = self.at();
        change(self);
        if self.place(self.wish.as_ref()).is_some() {
            self.active = self.wish.take();
        } else if self.place(self.active.as_ref()).is_none() {
            let shown = self.visible();
            let next = shown.get(at).or(shown.last());
            self.active = next.map(|slot| slot.key.clone());
        }
    }

    /// Fill in what is known about each tab. One after the other, so the first
    /// tab that shows is selected, and one that is known comes beside it.
    pub fn know(&mut self, known: impl Fn(&TabOf) -> Option<Arc<Doc>>) {
        for at in 0..self.slots.len() {
            self.change(|strip| {
                let slot = &mut strip.slots[at];
                slot.doc = known(&slot.of);
            });
        }
    }

    pub fn change_slot(&mut self, key: &str, change: impl FnOnce(&mut Slot)) {
        self.change(|strip| {
            if let Some(slot) = strip.slots.iter_mut().find(|slot| slot.key == key) {
                change(slot);
            }
        });
    }

    /// The user reads or does something in the tab on the screen, so none takes
    /// its place any more.
    pub fn stay(&mut self) {
        self.touched = true;
        self.wish = None;
    }

    /// The user goes to the tab at this place.
    pub fn pick(&mut self, at: usize) {
        self.stay();
        self.active = self.visible().get(at).map(|slot| slot.key.clone());
        if let Some(key) = self.active.clone() {
            self.change_slot(&key, |slot| slot.news = false);
        }
    }

    /// The user chose this one before. It can take a moment to show.
    pub fn wish(&mut self, key: &str) {
        self.touched = true;
        self.wish = Some(key.to_string());
        self.change(|_| ());
    }

    /// The user goes to the next or the previous tab.
    pub fn step(&mut self, by: isize) {
        let count = self.visible().len() as isize;
        if count > 0 {
            self.pick((self.at() as isize + by).rem_euclid(count) as usize);
        }
    }

    /// The same without going around the ends. `false` when there is no tab.
    pub fn turn(&mut self, by: isize) -> bool {
        let to = self.at().checked_add_signed(by);
        let to = to.filter(|to| *to < self.visible().len());
        to.map(|to| self.pick(to)).is_some()
    }

    /// There is something good to see. A tab that asks for it moves to the
    /// front and shows, unless the user is busy with another one. Only the
    /// first one takes the place on the screen: a view that changes twice under
    /// the eyes of the user is worse than a dot on a tab.
    pub fn ready(&mut self, key: &str) {
        // So many moved to the front before it.
        let front = self.slots.iter().filter(|slot| slot.front.is_some()).count();
        let earlier = self.place(Some(&key.to_string())).is_some_and(|at| at < self.at());
        let active = self.active.as_deref() == Some(key);
        let Some(slot) = self.slots.iter_mut().find(|slot| slot.key == key) else {
            return;
        };
        if !slot.of.tab.promote || slot.front.is_some() || slot.news {
            return;
        }
        if !slot.of.fixed && !self.touched {
            slot.front = Some(front);
        }
        // Where the user put the tabs in order, the first one matters most.
        let best = if slot.of.fixed { earlier } else { front == 0 };
        if best && !self.touched {
            self.active = Some(key.to_string());
        } else {
            slot.news = !active;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::plugin::Tab;

    fn tab(id: &str) -> TabOf {
        TabOf {
            plugin: "p".to_string(),
            tab: Tab {
                id: id.to_string(),
                maybe: id.starts_with("maybe"),
                promote: id.contains("site"),
                ..Tab::default()
            },
            fixed: id.ends_with("fixed"),
        }
    }

    fn strip(ids: &[&str]) -> Strip {
        let mut strip = Strip::new(ids.iter().map(|id| tab(id)).collect());
        strip.change(|_| ());
        strip
    }

    fn show(strip: &Strip) -> String {
        let at = strip.at();
        let shown = strip.visible().into_iter().enumerate().map(|(index, slot)| {
            let mark = if index == at { "*" } else { "" };
            let news = if slot.news { "!" } else { "" };
            format!("{mark}{}{news}", slot.of.tab.id)
        });
        shown.collect::<Vec<_>>().join(" ")
    }

    fn answer(strip: &mut Strip, key: &str, block: Option<Block>, fresh: bool) {
        strip.change_slot(key, |slot| {
            slot.doc = block.map(|block| Arc::new(Doc::of([block])));
            slot.fresh = fresh;
        });
    }

    fn note() -> Option<Block> {
        let text = "x".to_string();
        Some(Block::Note { text })
    }

    fn site() -> Option<Block> {
        let url = "http://localhost:1/".to_string();
        Some(Block::Site(Site { url, trusted: true }))
    }

    // spec: docs/specs/previews.md#2
    #[test]
    fn a_ready_site_comes_to_the_front_once() {
        let mut strip = strip(&["readme", "git", "site", "site2"]);
        assert_eq!(show(&strip), "*readme git site site2");
        strip.ready("p/site");
        assert_eq!(show(&strip), "*site readme git site2");
        strip.ready("p/site2");
        assert_eq!(show(&strip), "*site site2! readme git");
        strip.ready("p/readme");
        assert_eq!(show(&strip), "*site site2! readme git", "it never asked");
        strip.pick(1);
        assert_eq!(show(&strip), "site *site2 readme git");
    }

    // spec: docs/specs/previews.md#2
    #[test]
    fn nothing_moves_once_the_user_chose() {
        let mut strip = strip(&["readme", "git", "site"]);
        strip.step(1);
        strip.ready("p/site");
        assert_eq!(show(&strip), "readme *git site!");
        strip.step(1);
        assert_eq!(show(&strip), "readme git *site");
        strip.step(1);
        assert_eq!(show(&strip), "*readme git site");
    }

    #[test]
    fn a_wish_waits_for_its_tab() {
        let mut strip = strip(&["readme", "git", "maybe-site"]);
        strip.wish("p/maybe-site");
        assert_eq!(show(&strip), "*readme git");
        answer(&mut strip, "p/maybe-site", site(), true);
        assert_eq!(show(&strip), "readme git *maybe-site");
        strip.wish("p/gone");
        strip.pick(1);
        assert_eq!(show(&strip), "readme *git maybe-site");
        answer(&mut strip, "p/maybe-site", None, true);
        strip.wish("p/maybe-site");
        strip.stay();
        answer(&mut strip, "p/maybe-site", site(), true);
        assert_eq!(show(&strip), "readme *git maybe-site", "they read by now");
    }

    // spec: docs/specs/previews.md#4
    #[test]
    fn the_order_of_the_user_holds() {
        let mut first = strip(&["maybe-site-fixed", "readme"]);
        assert_eq!(show(&first), "*readme");
        answer(&mut first, "p/maybe-site-fixed", site(), true);
        first.ready("p/maybe-site-fixed");
        assert_eq!(show(&first), "*maybe-site-fixed readme");
        let mut last = strip(&["readme", "site-fixed"]);
        last.ready("p/site-fixed");
        assert_eq!(show(&last), "*readme site-fixed!");
        assert!(last.turn(1) && !last.turn(1), "it has an end");
        assert!(last.turn(-1) && !last.turn(-1));
        // One that came to the front goes where the user puts it.
        let mut moved = strip(&["readme", "git", "site"]);
        moved.ready("p/site");
        assert_eq!(show(&moved), "*site readme git");
        let mut fixed = tab("site");
        fixed.fixed = true;
        moved.update(vec![tab("readme"), fixed, tab("git")]);
        assert_eq!(show(&moved), "readme *site git");
    }

    // spec: docs/specs/previews.md#3
    #[test]
    fn a_tab_with_nothing_comes_and_goes_without_moving_the_user() {
        let mut strip = strip(&["maybe", "readme", "maybe2"]);
        assert_eq!(show(&strip), "*readme");
        answer(&mut strip, "p/maybe", note(), false);
        assert_eq!(show(&strip), "maybe *readme");
        answer(&mut strip, "p/maybe2", site(), false);
        assert_eq!(show(&strip), "maybe *readme", "an old address is no site");
        answer(&mut strip, "p/maybe2", site(), true);
        assert_eq!(show(&strip), "maybe *readme maybe2");
        answer(&mut strip, "p/maybe", None, true);
        assert_eq!(show(&strip), "*readme maybe2");
        strip.pick(1);
        answer(&mut strip, "p/maybe2", None, true);
        assert_eq!(show(&strip), "*readme", "the neighbor of a tab that is gone");
    }

    // spec: docs/specs/previews.md#3
    #[test]
    fn a_known_tab_does_not_take_the_place_of_the_first_one() {
        let mut strip = Strip::new(["maybe", "maybe2", "readme"].map(tab).into());
        strip.know(|of| Some(Arc::new(Doc::of(note().filter(|_| of.tab.id == "maybe2")))));
        assert_eq!(show(&strip), "maybe2 *readme");
    }

    #[test]
    fn a_load_that_nobody_has_any_more_stops_and_says_nothing() {
        let doc = |fresh| Preview::Doc { doc: Arc::new(Doc::of(note())), fresh };
        let looks = [(); 4].map(|()| Cancel::default());
        let mut strip = strip(&["readme", "git"]);
        let mut take = |turn, answer| {
            let mut took = false;
            strip.change_slot("p/git", |slot| {
                slot.load(turn, looks[turn as usize].clone());
                slot.take(turn, doc(false));
                // The one before it.
                took = turn > 0 && slot.take(turn - 1, doc(true));
                slot.take(turn, answer);
            });
            let git = strip.slot("p/git").expect("it is there");
            (
                took,
                git.is_done(),
                git.is_empty(),
                looks.iter().filter(|one| one.is_cancelled()).count(),
            )
        };
        assert_eq!(take(0, doc(true)), (false, false, false, 0));
        assert_eq!(take(1, Preview::Done(Ok(()))), (false, true, true, 2), "nothing came");
        assert_eq!(take(2, doc(true)), (false, false, false, 2));
        strip.update(vec![tab("readme")]);
        assert!(looks[2].is_cancelled(), "its tab is gone");
        assert!(!looks[3].is_cancelled());
    }

    #[test]
    fn new_tabs_of_an_item_keep_what_is_known() {
        let mut strip = strip(&["readme", "git"]);
        answer(&mut strip, "p/git", note(), true);
        strip.pick(1);
        strip.update(vec![tab("issues"), tab("git")]);
        assert_eq!(show(&strip), "issues *git");
        assert!(strip.active().is_some_and(|slot| slot.fresh));
        strip.update(Vec::new());
        assert!(strip.active().is_none());
    }
}
