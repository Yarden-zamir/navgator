//! What can lie above the panes, and how it opens, closes and takes keys.

use super::{make::For, many::Job, ActionMenu, CreateSheet, Form, Page, Shell};
use crate::{
    choice::{self, Choice, Pick},
    ui::Does,
};
use gpui::{px, Context, Entity, Keystroke, Pixels, Point, SharedString, Window};
use navgator_core::{
    command::{Chord, Command},
    item::{Item, ItemId},
    plugin::{Action, Values},
    problem::Problem,
};
use std::{collections::BTreeMap, sync::Arc};

pub struct Menu {
    pub title: SharedString,
    pub note: SharedString,
    pub choices: Vec<Choice>,
    pub text: String,
    /// The choices that fit the text.
    pub shown: Vec<usize>,
    pub at: usize,
    /// The items that the menu is about. News can change the selection below it.
    pub about: Vec<ItemId>,
    /// At the pointer. Without it, it is a dialog.
    pub place: Option<Point<Pixels>>,
}

/// What failed, to try it again.
#[derive(Clone)]
pub enum Again {
    Run(Action, Option<Arc<Item>>),
    /// Those of several that failed.
    Many(Vec<Job>),
    /// Ask the sources again.
    Look,
    No,
}

pub enum Overlay {
    Menu(Menu),
    Actions(Box<ActionMenu>),
    Create(Box<CreateSheet>),
    /// The theme at this place in `Shell::themes` shows on the whole app.
    Themes(usize),
    Form(Box<Form>),
    /// Ask before something that cannot be undone.
    Confirm(Action, Option<Arc<Item>>, Values),
    /// The same before an action for several items.
    Many(Vec<Job>),
    Progress(u64),
    /// The same for an action for several items.
    Batch(u64),
    /// With the item that it is about. The fixes are for that one.
    Problem(Problem, Option<Arc<Item>>, Again),
    /// With the names of the actions, by their ids.
    Keys(BTreeMap<String, String>),
    /// Beside the list and not above it, so that each change shows.
    Settings(Entity<Page>),
}

/// Commands that do something with the selected item.
pub(super) fn is_about_items(command: Command) -> bool {
    matches!(
        command,
        Command::Open
            | Command::Actions
            | Command::Create
            | Command::Copy
            | Command::CopyPath
            | Command::OpenPage
            | Command::EditTags
            | Command::EditNote
            | Command::Rename
            | Command::Hide
            | Command::Pin
            | Command::ContextMenu
    )
}

impl Menu {
    fn find(&mut self) {
        self.shown = choice::find(&self.choices, &self.text);
        self.at = 0;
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
        self.mark_panes(cx);
        self.overlay_scroll.set_offset(gpui::point(px(0.), px(0.)));
        self.apply_look(cx);
        self.apply_focus(window, cx);
        cx.notify();
    }

    pub(super) fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_recording(cx);
        // Back to the settings, when they opened this.
        self.overlay = self.behind.take().map(Overlay::Settings);
        self.mark_panes(cx);
        // The themes menu may have shown another one.
        self.apply_look(cx);
        self.apply_focus(window, cx);
        cx.notify();
    }

    /// Back, in a dialog.
    pub(super) fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.overlay {
            Some(Overlay::Menu(menu)) if !menu.text.is_empty() => {
                menu.text.clear();
                menu.find();
                cx.notify();
            }
            Some(Overlay::Actions(menu)) if menu.editor.is_some() => {
                menu.editor = None;
                self.apply_focus(window, cx);
                cx.notify();
            }
            Some(Overlay::Actions(menu)) if !menu.text.is_empty() => {
                menu.text.clear();
                menu.filter();
                cx.notify();
            }
            Some(Overlay::Form(form) | Overlay::Create(form))
                if form.fields.suggestions.picked.is_some() =>
            {
                form.fields.suggestions.leave();
                cx.notify();
            }
            // The work goes on; its result comes as a message.
            _ => {
                self.close(window, cx);
                self.stop_making(window, cx);
            }
        }
    }

    pub(super) fn show_menu(
        &mut self,
        title: &str,
        choices: Vec<Choice>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = choices.iter().position(|choice| choice.row.on);
        let menu = Menu {
            title: title.to_string().into(),
            note: SharedString::default(),
            shown: (0..choices.len()).collect(),
            choices,
            text: String::new(),
            at: on.unwrap_or(0),
            about: Vec::new(),
            place: None,
        };
        self.show_overlay(Overlay::Menu(menu), window, cx);
    }

    /// What was chosen in a menu is for the items that the menu names. Select
    /// them again when something else is by now, or do nothing.
    fn is_still_about(
        &mut self,
        pick: &Pick,
        about: &[ItemId],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let counts = match pick {
            Pick::Many(..) => true,
            Pick::Does(Does::Command(command)) => is_about_items(*command),
            _ => false,
        };
        let list = self.list.read(cx);
        let same = match about {
            [] => true,
            [one] => list.item().is_some_and(|item| item.id == *one) && self.many.is_empty(),
            many => list.chosen_ids() == many,
        };
        if !counts || same {
            return true;
        }
        if let [one] = about {
            if self.host.catalog().at(one).is_some() {
                self.go(one.clone(), window, cx);
                self.selected(window, cx);
                return true;
            }
        }
        self.say(
            "The list changed meanwhile, so nothing was done",
            window,
            cx,
        );
        false
    }

    pub(super) fn show_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = &self.config.look.theme;
        let at = self.themes.all.iter().position(|theme| theme.id == *now);
        self.show_overlay(Overlay::Themes(at.unwrap_or(0)), window, cx);
    }

    pub(super) fn use_theme(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let theme = &self.themes.all[at];
        let (what, id) = (format!("Theme: {}", theme.name), theme.id.clone());
        self.set(&what, "look.theme", &id.into(), window, cx);
        self.config = self.host.config();
        self.close(window, cx);
    }

    /// Choose the row at this place of a menu.
    pub(super) fn pick_at(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Overlay::Menu(menu)) = &self.overlay else {
            return;
        };
        let Some(choice) = menu.shown.get(at).map(|&at| &menu.choices[at]) else {
            return;
        };
        let (pick, about) = (choice.pick.clone(), menu.about.clone());
        self.close(window, cx);
        if self.is_still_about(&pick, &about, window, cx) {
            self.pick(pick, window, cx);
        }
    }

    /// Keys of every dialog but a form.
    pub(super) fn menu_key(
        &mut self,
        command: Option<Command>,
        keystroke: &Keystroke,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let by = match (command, chord.key.as_str()) {
            (Some(Command::MenuUp), _) => -1,
            (Some(Command::MenuDown), _) => 1,
            _ => 0,
        };
        let pick = command == Some(Command::MenuPick);
        let themes = self.themes.all.len();
        match &mut self.overlay {
            Some(Overlay::Menu(menu)) => {
                let count = menu.shown.len();
                if by != 0 && count > 0 {
                    menu.at = (menu.at as isize + by).rem_euclid(count as isize) as usize;
                    self.overlay_scroll.scroll_to_item(menu.at);
                } else if pick {
                    let at = menu.at;
                    return self.pick_at(at, window, cx);
                } else if chord.key == "backspace" {
                    menu.text.pop();
                    menu.find();
                } else if crate::keys::types(keystroke) {
                    menu.text
                        .push_str(keystroke.key_char.as_deref().unwrap_or_default());
                    menu.find();
                    self.overlay_scroll.scroll_to_item(0);
                }
            }
            Some(Overlay::Themes(at)) => {
                let by = match chord.key.as_str() {
                    "left" => -1,
                    "right" | "tab" => 1,
                    _ => by,
                };
                if by != 0 {
                    *at = (*at as isize + by).rem_euclid(themes as isize) as usize;
                    self.apply_look(cx);
                } else if pick {
                    let at = *at;
                    return self.use_theme(at, window, cx);
                }
            }
            Some(Overlay::Confirm(..) | Overlay::Many(_)) if pick => self.confirm(window, cx),
            Some(Overlay::Problem(problem, about, again)) if pick => {
                let fix = problem.fixes.first().cloned();
                let about = about.clone();
                let again = if problem.again {
                    again.clone()
                } else {
                    Again::No
                };
                self.close(window, cx);
                if let Some(fix) = fix {
                    self.start(fix, about, window, cx);
                } else {
                    self.again(again, window, cx);
                }
            }
            _ if by != 0 => {
                let mut offset = self.overlay_scroll.offset();
                offset.y = (offset.y - window.rem_size() * (3. * by as f32))
                    .clamp(-self.overlay_scroll.max_offset().y, px(0.));
                self.overlay_scroll.set_offset(offset);
            }
            _ => {}
        }
        cx.notify();
    }

    pub(super) fn again(&mut self, again: Again, window: &mut Window, cx: &mut Context<Self>) {
        match again {
            Again::Run(action, item) => self.start(action, item, window, cx),
            Again::Many(jobs) => self.run_many(jobs, window, cx),
            Again::Look => self.command(Command::Refresh, window, cx),
            Again::No => {}
        }
    }

    /// The user said yes.
    pub(super) fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Overlay::Many(jobs)) = &mut self.overlay {
            let jobs = std::mem::take(jobs);
            self.close(window, cx);
            return self.run_many(jobs, window, cx);
        }
        if let Some(Overlay::Confirm(action, item, values)) = self.overlay.take() {
            self.close(window, cx);
            let who = match std::mem::take(&mut self.handed_over) {
                true => For::Shell,
                false => For::Nobody,
            };
            self.start_now(action, item, values, who, window, cx);
        }
    }
}
