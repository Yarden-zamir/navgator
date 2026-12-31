//! What can lie above the panes, and how it opens and closes.

use super::{runs::Job, Form, Menu, Page, Presets, Shell};
use gpui::{point, px, App, Context, Entity, Window};
use gpui_component::input::InputState;
use navgator_core::{
    command::{Chord, Command},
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

pub enum Overlay {
    Menu(Box<Menu>),
    /// The theme at this place in `Shell::themes` shows on the whole app.
    Themes(usize),
    Form(Box<Form>),
    /// Ask before something that cannot be undone.
    Confirm(Vec<Job>),
    /// The run with this number.
    Progress(u64),
    Problem(Failure),
    Keys,
    /// What the product is for.
    Presets(Presets),
    /// Waits for a key that works in every app, for the action with this name.
    Record(String),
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
            (_, "right" | "tab") => 1,
            _ => 0,
        };
        let pick = command == Some(Command::MenuPick);
        match &mut self.overlay {
            Some(Overlay::Themes(at)) if by != 0 => {
                let count = self.themes.all.len() as isize;
                *at = (*at as isize + by).rem_euclid(count) as usize;
                self.apply_look(cx);
            }
            Some(Overlay::Themes(at)) if pick => {
                let at = *at;
                self.use_theme(at, window, cx);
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
            Some(Overlay::Problem(failure)) if pick => {
                let Failure { problem, item, again, together } = failure.clone();
                self.close(window, cx);
                match problem.fixes.into_iter().next() {
                    Some(fix) => self.start(Job::new(fix, item), window, cx),
                    None if problem.again => self.try_again(again, together, window, cx),
                    None => {}
                }
            }
            _ if matches!(command, Some(Command::MenuUp | Command::MenuDown)) => {
                let mut offset = self.overlay_scroll.offset();
                offset.y = (offset.y - window.rem_size() * (3. * by as f32))
                    .clamp(-self.overlay_scroll.max_offset().y, px(0.));
                self.overlay_scroll.set_offset(offset);
            }
            _ => {}
        }
        cx.notify();
    }

    /// The user said yes.
    pub(super) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::Confirm(jobs)) =
            self.overlay.take_if(|it| matches!(it, Overlay::Confirm(_)))
        {
            self.close(window, cx);
            self.run_jobs(jobs, window, cx);
        }
    }

    pub(super) fn show_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = &self.config.look.theme;
        let at = self.themes.all.iter().position(|theme| theme.id == *now);
        self.show_overlay(Overlay::Themes(at.unwrap_or(0)), window, cx);
    }

    pub(super) fn use_theme(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let theme = &self.themes.all[at];
        let (what, id) = (format!("Theme: {}", theme.name), theme.id.clone());
        self.set(&what, "look.theme", &id.into(), cx);
        self.config = self.host.config();
        self.close(window, cx);
    }
}
