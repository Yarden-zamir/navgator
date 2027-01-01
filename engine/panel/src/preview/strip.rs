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

    /// `maybe` hides while it has nothing, a `site` wants to the front, and the
    /// user put a `fixed` one in its place.
    fn tabs(ids: &str) -> Vec<TabOf> {
        let tab = |id: &str| {
            let (maybe, promote) = (id.starts_with("maybe"), id.contains("site"));
            let tab = Tab { id: id.to_string(), maybe, promote, ..Tab::default() };
            TabOf { plugin: "p".to_string(), tab, fixed: id.ends_with("fixed") }
        };
        ids.split_whitespace().map(tab).collect()
    }

    fn doc(what: &str) -> Arc<Doc> {
        let url = "http://localhost:1/".to_string();
        Arc::new(Doc::of(match what {
            "site" | "old" => Some(Block::Site(Site { url, trusted: true })),
            "note" => Some(Block::Note { text: "x".to_string() }),
            _ => None,
        }))
    }

    fn show(strip: &Strip) -> String {
        let shown = strip.visible().into_iter().enumerate().map(|(at, slot)| {
            let mark = if at == strip.at() { "*" } else { "" };
            format!("{mark}{}{}", slot.of.tab.id, if slot.news { "!" } else { "" })
        });
        shown.collect::<Vec<_>>().join(" ")
    }

    /// The tabs of an item, then what happens and what the user sees.
    const WALKS: &str = "
        tabs readme git site site2     *readme git site site2
        ready readme                   *readme git site site2
        ready site                     *site readme git site2
        ready site2                    *site site2! readme git
        ready readme                   *site site2! readme git
        pick 1                         site *site2 readme git
        ready site                     site *site2 readme git
        tabs readme git site           *readme git site
        step 1                         readme *git site
        ready site                     readme *git site!
        step 1                         readme git *site
        step 1                         *readme git site
        step -1                        readme git *site
        turn 1                         readme git *site
        turn -2                        *readme git site
        turn -1                        *readme git site
        tabs readme git maybe-site     *readme git
        wish maybe-site                *readme git
        site maybe-site                readme git *maybe-site
        wish gone                      readme git *maybe-site
        pick 1                         readme *git maybe-site
        none maybe-site                readme *git
        wish maybe-site                readme *git
        stay                           readme *git
        site maybe-site                readme *git maybe-site
        tabs maybe-site-fixed readme   *readme
        site maybe-site-fixed          maybe-site-fixed *readme
        ready maybe-site-fixed         *maybe-site-fixed readme
        tabs readme site-fixed         *readme site-fixed
        ready site-fixed               *readme site-fixed!
        tabs maybe readme maybe2       *readme
        note maybe                     maybe *readme
        old maybe2                     maybe *readme
        site maybe2                    maybe *readme maybe2
        none maybe                     *readme maybe2
        pick 1                         readme *maybe2
        none maybe2                    *readme
        note maybe                     maybe *readme
        news issues maybe              issues *maybe
        news                           ";

    // spec: docs/specs/previews.md#2,3,4
    #[test]
    fn the_tabs_move_for_what_is_ready_and_never_for_a_user_who_chose() {
        let mut strip = Strip::default();
        for line in WALKS.lines().skip(1) {
            let (step, shows) = line[8..].split_at(31.min(line.len() - 8));
            let (what, of) = step.trim().split_once(' ').unwrap_or((step.trim(), ""));
            let (key, number) = (format!("p/{of}"), of.parse().unwrap_or(0));
            match what {
                "tabs" => {
                    strip = Strip::new(tabs(of));
                    strip.change(|_| ());
                }
                // The same item has others now.
                "news" => strip.update(tabs(of)),
                "ready" => strip.ready(&key),
                "pick" => strip.pick(number as usize),
                "step" => strip.step(number),
                "turn" => {
                    let moves = show(&strip) != shows;
                    assert_eq!(strip.turn(number), moves, "{line}");
                }
                "wish" => strip.wish(&key),
                "stay" => strip.stay(),
                _ => strip.change_slot(&key, |slot| {
                    (slot.doc, slot.fresh) = (Some(doc(what)), what != "old");
                }),
            }
            assert_eq!(show(&strip), shows, "{line}");
            let active = strip.active().map(|slot| format!("*{}", slot.of.tab.id));
            let marked = shows.split(' ').find(|tab| tab.starts_with('*'));
            assert_eq!(active.as_deref(), marked.map(|tab| tab.trim_end_matches('!')), "{line}");
        }
        // One that is known comes beside the first one, and not in its place.
        let mut strip = Strip::new(tabs("maybe maybe2 readme"));
        strip.know(|of| Some(doc(if of.tab.id == "maybe2" { "note" } else { "" })));
        assert_eq!(show(&strip), "maybe2 *readme");
        // One that came to the front goes where the user puts it.
        let mut strip = Strip::new(tabs("readme git site"));
        strip.ready("p/site");
        let mut moved = tabs("readme site git");
        moved[1].fixed = true;
        strip.update(moved);
        assert_eq!(show(&strip), "readme *site git");
    }

    #[test]
    fn a_load_that_nobody_has_any_more_stops_and_says_nothing() {
        let news = |fresh| Preview::Doc { doc: doc("note"), fresh };
        let looks = [(); 2].map(|()| Cancel::default());
        let mut slot = Slot::default();
        assert!(slot.is_waiting() && !slot.is_loading());
        slot.load(0, looks[0].clone());
        // What was known shows, then the news, and they stay.
        assert!(slot.take(0, news(false)) && !slot.is_empty() && !slot.fresh);
        assert!(slot.take(0, news(true)) && slot.fresh && !slot.is_waiting() && !slot.is_done());
        assert!(slot.take(0, Preview::Done(Ok(()))) && !slot.is_empty() && !slot.is_loading());
        slot.load(1, looks[1].clone());
        assert!(looks[0].is_cancelled() && !looks[1].is_cancelled());
        assert!(!slot.take(0, Preview::Done(Ok(()))) && slot.is_loading(), "an old answer");
        // What is on the screen is newer, and then nothing came.
        assert!(slot.take(1, news(false)) && slot.fresh);
        assert!(slot.take(1, Preview::Done(Ok(()))) && slot.is_done() && slot.is_empty());
        assert!(looks[1].is_cancelled());
    }
}
