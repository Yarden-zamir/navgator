//! What can lie above the panes, and how it opens and closes.

use super::{Form, Menu, Page, Presets, Question, Shell};
use crate::setting;
use gpui::{point, px, App, Context, Entity, Window};
use gpui_component::input::InputState;
use navgator_core::{
    command::{Chord, Command},
    config::Doing,
    flow::Job,
    item::Item,
    problem::Problem,
};
use std::sync::Arc;

/// What went wrong, and the ways on.
#[derive(Clone)]
pub struct Failure {
    pub problem: Problem,
    /// The fixes are for this one, whatever is selected by now.
    pub item: Option<Arc<Item>>,
    /// What to start for another try.
    pub again: Vec<Job>,
    /// They ran together, and do so once more, also when one is left. The user
    /// said yes to them already.
    pub together: bool,
}

/// Waits for a key that works in every app, for the action with this name.
pub struct Record {
    pub name: String,
    pub doing: Doing,
}

impl Failure {
    /// How many buttons it has.
    fn ways_out(&self) -> usize {
        self.problem.fixes.len() + usize::from(self.problem.again && !self.again.is_empty())
    }
}

fn is_up_or_down(command: Option<Command>) -> bool {
    matches!(command, Some(Command::MenuUp | Command::MenuDown))
}

pub enum Overlay {
    Menu(Box<Menu>),
    /// The theme with this id shows on the whole app.
    Themes(String),
    Form(Box<Form>),
    /// Ask before something that cannot be undone.
    Confirm(Question),
    /// The run with this number.
    Progress(u64),
    Problem(Failure),
    Keys,
    /// What the product is for.
    Presets(Presets),
    Record(Record),
    /// Beside the list and not above it, so that each change shows.
    Settings(Entity<Page>),
}

impl Overlay {
    /// The text field that has the keyboard.
    pub(super) fn input(&self, cx: &App) -> Option<Entity<InputState>> {
        match self {
            Self::Form(form) => form.fields.input(),
            Self::Menu(menu) => menu.editor()?.read(cx).input(),
            _ => None,
        }
    }

    /// It holds work that would be lost from sight.
    pub(super) fn is_work(&self) -> bool {
        match self {
            Self::Form(_) | Self::Progress(_) | Self::Settings(_) => true,
            Self::Menu(menu) => menu.editor().is_some(),
            Self::Confirm(question) => question.has_form(),
            _ => false,
        }
    }
}

impl Shell {
    pub(super) fn show_overlay(
        &mut self,
        overlay: Overlay,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Overlay::Settings(page)) = &self.overlay {
            self.behind = Some(page.clone());
        }
        if matches!(overlay, Overlay::Settings(_)) {
            self.behind = None;
        }
        self.overlay = Some(overlay);
        self.stop = 0;
        self.overlay_scroll.set_offset(point(px(0.), px(0.)));
        self.overlay_changed(window, cx);
    }

    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_recording(cx);
        // Back to the settings, when they opened this.
        self.overlay = self.behind.take().map(Overlay::Settings);
        self.overlay_changed(window, cx);
    }

    fn overlay_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.mark_panes(cx);
        // The dialog of the themes shows another one.
        self.apply_look(cx);
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Back, in a dialog.
    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stays = match &mut self.overlay {
            Some(Overlay::Menu(menu)) => menu.go_back(),
            Some(Overlay::Form(form)) => form.fields.suggestions.leave(),
            _ => false,
        };
        if stays {
            self.apply_focus(window, cx);
            return cx.notify();
        }
        if self.form_again(window, cx) {
            return;
        }
        // The work goes on; its result comes as a message.
        self.close(window, cx);
        self.stop_making(window, cx);
    }

    /// Keys of every dialog but a form.
    pub(super) fn dialog_key(
        &mut self,
        command: Option<Command>,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by = match (command, chord.key.as_str()) {
            (Some(Command::MenuUp), _) => -1,
            (Some(Command::MenuDown), _) => 1,
            // The themes stand side by side.
            (_, "left") => -1,
            (_, "right") => 1,
            (Some(Command::PreviousPane), _) => -1,
            (Some(Command::NextPane), _) => 1,
            _ => 0,
        };
        let tab = matches!(command, Some(Command::NextPane | Command::PreviousPane));
        let pick = command == Some(Command::MenuPick);
        let press = pick || command == Some(Command::Press);
        match &mut self.overlay {
            // From the themes to light and dark, and back.
            Some(Overlay::Themes(_)) if tab => self.stop = 1 - self.stop.min(1),
            Some(Overlay::Themes(_)) if by != 0 && self.stop == 1 => {
                let all = setting::MODE.choices(&self.config);
                let on = all.iter().position(|choice| choice.row.on).unwrap_or(0);
                if let Some(to) = on.checked_add_signed(by).and_then(|at| all.get(at)) {
                    self.pick(to.pick.clone(), window, cx);
                }
            }
            Some(Overlay::Problem(failure)) if by != 0 && !is_up_or_down(command) => {
                let count = failure.ways_out().max(1) as isize;
                self.stop = (self.stop as isize + by).rem_euclid(count) as usize;
            }
            Some(Overlay::Progress(_)) if tab => self.stop = 1 - self.stop.min(1),
            Some(Overlay::Progress(_)) if press && self.stop == 1 => self.stop_shown(window, cx),
            Some(Overlay::Themes(id)) if by != 0 => {
                id.clone_from(&self.host.themes().beside(id, by).id);
                self.apply_look(cx);
            }
            Some(Overlay::Themes(id)) if pick => {
                let id = std::mem::take(id);
                self.use_theme(&id, window, cx);
            }
            Some(Overlay::Presets(presets)) if by != 0 => {
                let count = presets.all.len() as isize;
                presets.at = (presets.at as isize + by).rem_euclid(count.max(1)) as usize;
            }
            Some(Overlay::Presets(presets)) if pick => {
                let at = presets.at;
                self.use_preset(at, window, cx);
            }
            Some(Overlay::Confirm(_)) if pick => self.confirm(window, cx),
            Some(Overlay::Problem(failure)) if press => {
                let at = self.stop;
                let Failure { problem, item, again, together } = failure.clone();
                self.close(window, cx);
                match problem.fixes.into_iter().nth(at) {
                    Some(fix) => self.start(Job::new(fix, item), window, cx),
                    None if problem.again => self.try_again(again, together, window, cx),
                    None => {}
                }
            }
            _ => {
                let most = self.overlay_scroll.max_offset().y;
                let page = self.overlay_scroll.bounds().size.height * 0.85;
                let far = match command {
                    Some(Command::MenuUp | Command::MenuDown) => window.rem_size() * 3. * by as f32,
                    Some(Command::PageUp) => -page,
                    Some(Command::PageDown) => page,
                    Some(Command::First) => -most,
                    Some(Command::Last) => most,
                    _ => return,
                };
                let mut offset = self.overlay_scroll.offset();
                offset.y = (offset.y - far).clamp(-most, px(0.));
                self.overlay_scroll.set_offset(offset);
            }
        }
        cx.notify();
    }

    pub(super) fn show_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.host.themes().get(&self.config.look.theme).id.clone();
        self.show_overlay(Overlay::Themes(id), window, cx);
    }

    pub(super) fn use_theme(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.check(self.host.use_theme(self.host.themes().get(id)), cx);
        self.config = self.host.config();
        self.close(window, cx);
    }
}
