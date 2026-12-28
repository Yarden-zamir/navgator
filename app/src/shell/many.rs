//! One action for several items. It runs for a few of them at a time, and one
//! message says how it went.

use super::{make::For, tasks::QUIET, Again, Lead, Overlay, Shell};
use crate::{
    choice::{sign, Choice, Pick},
    components::MenuRow,
    platform,
    ui::Ui,
};
use gpui::{Context, Pixels, Point, Window};
use navgator_core::{
    command::Command,
    item::Item,
    plugin::{Action, Values},
    problem::Problem,
};
use std::{collections::VecDeque, sync::Arc, time::Duration};

/// More at once would keep this Mac or a server busy.
const AT_ONCE: usize = 4;
/// A program that runs for longer is one that the user works in, such as an
/// editor that ends when its window closes. The next item does not wait for it.
const OPENED: Duration = Duration::from_secs(3);
/// Nobody wants more windows than this without a question.
const SURE: usize = 6;
/// So many names fit in a message.
const NAMED: usize = 12;

pub type Job = (Action, Arc<Item>);

pub struct Batch {
    label: String,
    all: usize,
    done: usize,
    waits: VecDeque<Job>,
    failed: Vec<(Problem, Job)>,
    stay: bool,
    stopped: bool,
    /// What the user had done when it began, and whether they saw the panel.
    began: (u64, bool),
}

impl Shell {
    /// The actions that every selected item has. Those that ask for values are
    /// for one item.
    pub(super) fn common_actions(&self, items: &[Arc<Item>]) -> Vec<Action> {
        let mut all = items.iter().map(|item| self.host.actions(item));
        let mut common = all.next().unwrap_or_default();
        common.retain(|action| action.fields.is_empty());
        for others in all {
            common.retain(|action| {
                others.iter().any(|other| {
                    other.fields.is_empty()
                        && (&other.plugin, &other.id) == (&action.plugin, &action.id)
                })
            });
        }
        common
    }

    /// Start one of the common actions, or ask first.
    pub(super) fn start_many(
        &mut self,
        plugin: &str,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Each item has its own values for the same action.
        let jobs = self.many.iter().filter_map(|item| {
            let mut actions = self.host.actions(item).into_iter();
            let action = actions.find(|one| one.plugin == plugin && one.id == id)?;
            Some((action, Arc::clone(item)))
        });
        let jobs = jobs.collect::<Vec<_>>();
        let asks = jobs.iter().any(|(action, _)| action.confirm.is_some());
        // Work in the background needs no question.
        let opens = jobs.len() > SURE && jobs.iter().any(|(action, _)| !action.stay);
        if asks || opens {
            return self.show_overlay(Overlay::Many(jobs), window, cx);
        }
        self.run_many(jobs, window, cx);
    }

    pub(super) fn run_many(&mut self, jobs: Vec<Job>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((first, _)) = jobs.first() else {
            return self.say("None of them has this action now", window, cx);
        };
        let batch = Batch {
            label: first.label.clone(),
            stay: first.stay,
            all: jobs.len(),
            done: 0,
            failed: Vec::new(),
            waits: jobs.into(),
            stopped: false,
            began: (self.list.read(cx).deeds, self.visible),
        };
        let id = self.next_id();
        self.batches.insert(id, batch);
        for _ in 0..AT_ONCE {
            self.next_job(id, window, cx);
        }
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(QUIET).await;
            let _ = this.update_in(cx, |this, window, cx| {
                let began = this.batches.get(&id).map(|batch| batch.began);
                if began.is_some_and(|began| this.is_idle(began, cx)) {
                    this.show_overlay(Overlay::Batch(id), window, cx);
                }
            });
        })
        .detach();
    }

    /// What runs stops, and nothing more starts.
    pub(super) fn stop_many(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.close(window, cx);
        let Some(batch) = self.batches.get_mut(&id) else {
            return;
        };
        batch.stopped = true;
        batch.all -= batch.waits.len();
        batch.waits.clear();
        for run in self.runs.values().filter(|run| run.batch == Some(id)) {
            run.cancel.cancel();
        }
    }

    /// How far it is: what runs, how many are done, and of how many.
    pub(super) fn batch_progress(&self, id: u64) -> Option<(&str, usize, usize)> {
        let batch = self.batches.get(&id)?;
        Some((&batch.label, batch.done, batch.all))
    }

    fn next_job(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let batch = self.batches.get_mut(&id).filter(|_| !self.quitting);
        let Some((action, item)) = batch.and_then(|batch| batch.waits.pop_front()) else {
            return;
        };
        self.start_now(action, Some(item), Values::new(), For::Nobody, window, cx);
        let run = self.counter;
        if let Some(run) = self.runs.get_mut(&run) {
            run.batch = Some(id);
        }
    }

    /// This run opened a program. Start the next one also when it stays open.
    pub(super) fn go_on_beside(
        &mut self,
        id: u64,
        run: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(OPENED).await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.is_performing(run) {
                    this.next_job(id, window, cx);
                }
            });
        })
        .detach();
    }

    /// One of them ended.
    pub(super) fn job_done(
        &mut self,
        id: u64,
        failed: Option<(Problem, Job)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(batch) = self.batches.get_mut(&id) else {
            return;
        };
        batch.done += 1;
        batch.failed.extend(failed);
        if batch.done < batch.all {
            cx.notify();
            return self.next_job(id, window, cx);
        }
        let Some(batch) = self.batches.remove(&id) else {
            return;
        };
        let shown = matches!(self.overlay, Some(Overlay::Batch(shown)) if shown == id);
        let awaited = shown && self.visible == batch.began.1 || self.is_idle(batch.began, cx);
        if shown {
            self.close(window, cx);
        }
        let (label, all) = (batch.label, batch.all);
        if !batch.failed.is_empty() {
            let lines = batch.failed.iter().take(NAMED).map(|(problem, (_, item))| {
                let why = problem.cause.as_deref().unwrap_or_default();
                format!("{}: {} {why}", item.name, problem.title)
                    .trim()
                    .to_string()
            });
            let lines = lines.collect::<Vec<_>>().join("\n");
            let count = batch.failed.len();
            let problem = Problem::new(format!("{label} failed for {count} of {all}"))
                .because(lines)
                .try_again();
            let jobs = batch.failed.into_iter().map(|(_, job)| job).collect();
            let lead = Lead::Problem(problem.clone(), None, Again::Many(jobs));
            return self.set_toast(problem.title, lead, window, cx);
        }
        let end = if batch.stopped {
            "then stopped"
        } else {
            "done"
        };
        self.say(format!("{label}: {all} {end}"), window, cx);
        if !batch.stay && !batch.stopped && awaited && self.visible && !platform::ALWAYS_THERE {
            self.dismiss(true, window, cx);
        }
    }

    /// The menu for all selected items.
    pub(super) fn many_choices(&self, cx: &Context<Self>) -> Vec<Choice> {
        let ui = Ui::get(cx);
        let mut choices = self
            .common
            .iter()
            .map(|action| {
                let mut choice = Choice::action(action.clone(), None, ui);
                choice.pick = Pick::Many(action.plugin.clone(), action.id.clone());
                choice
            })
            .collect::<Vec<_>>();
        let own = [Command::CopyPath, Command::EditTags, Command::Hide];
        let mut own = own.map(|command| Choice::command(command, ui)).to_vec();
        own.push(Choice {
            row: MenuRow {
                icon: sign("\u{f00d}"),
                label: "Select only one".into(),
                ..MenuRow::default()
            },
            pick: Pick::One,
        });
        if let Some(first) = own.first_mut() {
            first.row.line = !choices.is_empty();
        }
        choices.append(&mut own);
        choices
    }

    pub(super) fn show_many(
        &mut self,
        place: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = format!("{} items", self.many.len());
        let choices = self.many_choices(cx);
        let about = self.list.read(cx).chosen_ids();
        self.show_menu(&title, choices, window, cx);
        if let Some(Overlay::Menu(menu)) = &mut self.overlay {
            (menu.place, menu.about) = (place, about);
        }
    }

    /// Hide all of them, or show them again when they are all hidden.
    pub(super) fn hide_many(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.list.read(cx).chosen_ids();
        let catalog = self.host.catalog();
        let hidden = |id| catalog.get(id).is_some_and(|entry| entry.hidden);
        let hide = !ids.iter().all(hidden);
        for id in &ids {
            if let Err(problem) = self.host.mark(id, |mark| mark.hidden = Some(hide)) {
                return self.trouble(problem, window, cx);
            }
        }
        let what = if hide {
            "hidden. A search still finds them."
        } else {
            "back in the list."
        };
        self.say(format!("{} items are {what}", ids.len()), window, cx);
        // They have no rows any more.
        self.list.update(cx, |list, cx| list.choose_one(cx));
    }
}

/// What happens to each of them, for the question.
pub fn told(jobs: &[Job]) -> Vec<String> {
    let mut lines = jobs
        .iter()
        .take(NAMED)
        .map(|(action, item)| action.confirm.clone().unwrap_or_else(|| item.name.clone()))
        .collect::<Vec<_>>();
    if jobs.len() > NAMED {
        lines.push(format!("and {} more", jobs.len() - NAMED));
    }
    lines
}
