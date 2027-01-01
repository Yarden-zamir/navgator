//! The menus: a few values, what can be done with an item, and all of its
//! actions, which can also be changed there.

use super::{
    settings::{Edit, Editor, EditorEvent, SettingsEvent, Shared, Spot},
    Overlay, Shell,
};
use crate::{
    choice::{self, sign, ActionDo, Choice, Pick},
    keys,
    ui::{Does, Ui},
};
use gpui::{
    prelude::*, Context, Entity, Keystroke, Pixels, Point, ScrollHandle, SharedString,
    Subscription, Window,
};
use navgator_core::{
    command::{Chord, Command},
    config::{ActionOverride, Config},
    item::{Item, ItemId},
    plugin::Action,
    user,
};
use serde_json::json;
use std::sync::Arc;

#[derive(Default)]
pub struct Menu {
    pub title: SharedString,
    pub choices: Vec<Choice>,
    pub text: String,
    /// The choices that fit the text.
    pub shown: Vec<usize>,
    pub at: usize,
    /// The button of that row that has the keyboard.
    pub tool: Option<usize>,
    /// The items that the menu is about. News can change the selection below it.
    pub about: Vec<ItemId>,
    /// At the pointer. Without it, it is a dialog.
    pub place: Option<Point<Pixels>>,
    /// Only the menu of all actions has it.
    pub acting: Option<Acting>,
}

/// The menu of all actions of an item.
pub struct Acting {
    pub item: Arc<Item>,
    show_hidden: bool,
    /// Stands in the place of the menu.
    editor: Option<(Entity<Editor>, Subscription)>,
    /// Of the editor.
    pub scroll: ScrollHandle,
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
            | Command::TakeAway
            | Command::Pin
            | Command::ContextMenu
    )
}

/// Parts of a menu, with a line between them.
pub(super) fn parts(parts: impl IntoIterator<Item = Vec<Choice>>) -> Vec<Choice> {
    let mut all = Vec::new();
    for mut part in parts {
        if let Some(first) = part.first_mut() {
            first.row.line = !all.is_empty();
        }
        all.append(&mut part);
    }
    all
}

/// The action that a choice starts.
fn action_of(choice: &Choice) -> Option<&Action> {
    match &choice.pick {
        Pick::Does(Does::Action(action, _)) => Some(action),
        // The row of a hidden one shows it again.
        Pick::Action(ActionDo::Hide(action, _)) => Some(action),
        _ => None,
    }
}

/// The same for one of the user.
fn own_action(choice: &Choice) -> Option<&Action> {
    action_of(choice).filter(|action| action.plugin == user::ID)
}

/// What finds a choice in the menu of actions.
fn words(choice: &Choice) -> String {
    let action = match &choice.pick {
        Pick::Does(Does::Action(action, _)) => action,
        Pick::Action(ActionDo::Hide(action, _)) => action,
        Pick::Action(ActionDo::Edit(None)) => return "add an action new".to_string(),
        _ => return String::new(),
    };
    format!("{} {}", action.label, action.plugin).to_lowercase()
}

/// What can be done with an action beside starting it.
pub(super) struct Tool {
    pub sign: &'static str,
    pub name: &'static str,
    pub key: Option<Command>,
    pub does: ActionDo,
}

pub(super) fn tools(pick: &Pick) -> Vec<Tool> {
    let (action, hidden) = match pick {
        Pick::Does(Does::Action(action, _)) => (&**action, false),
        Pick::Action(ActionDo::Hide(action, _)) => (action, true),
        _ => return Vec::new(),
    };
    let tool = |sign, name, key, does| Tool { sign, name, key, does };
    let shortcut =
        || tool("\u{f11c}", "A key for it in every app", None, ActionDo::Shortcut(action.clone()));
    if action.plugin == user::ID {
        let edit = ActionDo::Edit(Some(action.id.clone()));
        vec![shortcut(), tool("\u{f044}", "Edit action", Some(Command::EditEntry), edit)]
    } else if hidden {
        vec![tool("\u{f06e}", "Show again", None, ActionDo::Hide(action.clone(), false))]
    } else {
        let up = ActionDo::MoveUp(action.clone());
        let hide = ActionDo::Hide(action.clone(), true);
        vec![
            shortcut(),
            tool("\u{f062}", "Move up", Some(Command::MoveUp), up),
            tool("\u{f070}", "Hide action", None, hide),
        ]
    }
}

impl Menu {
    pub(super) fn new(title: impl Into<SharedString>, choices: Vec<Choice>) -> Self {
        let on = choices.iter().position(|choice| choice.row.on);
        let shown = (0..choices.len()).collect();
        Self { title: title.into(), choices, shown, at: on.unwrap_or(0), ..Self::default() }
    }

    pub fn editor(&self) -> Option<&Entity<Editor>> {
        self.acting.as_ref()?.editor.as_ref().map(|(editor, _)| editor)
    }

    fn choice(&self) -> Option<&Choice> {
        self.shown.get(self.at).map(|&at| &self.choices[at])
    }

    /// The buttons of the row at this place that have no key of their own.
    fn stops(&self) -> Vec<Tool> {
        let pick = self.choice().filter(|_| self.acting.is_some()).map(|choice| &choice.pick);
        let all = pick.map(tools).unwrap_or_default();
        all.into_iter().filter(|tool| tool.key.is_none()).collect()
    }

    /// From a row to its buttons, then to the next row, and round at the end.
    fn next_stop(&mut self, by: isize) {
        let to = self.tool.map_or(0, |at| at + 1).checked_add_signed(by);
        match to.filter(|to| *to <= self.stops().len()) {
            Some(to) => self.tool = to.checked_sub(1),
            None => {
                let count = self.shown.len().max(1) as isize;
                self.at = (self.at as isize + by).rem_euclid(count) as usize;
                self.tool = if by < 0 { self.stops().len().checked_sub(1) } else { None };
            }
        }
    }

    fn find(&mut self) {
        (self.at, self.tool) = (0, None);
        if self.acting.is_none() {
            self.shown = choice::find(&self.choices, &self.text);
            return;
        }
        // The actions keep their order, which is the order of the keys.
        let text = self.text.to_lowercase();
        let fits = |choice: &Choice| {
            let have = words(choice);
            text.split_whitespace().all(|word| have.contains(word))
        };
        let all = self.choices.iter().enumerate();
        self.shown = all.filter(|(_, choice)| fits(choice)).map(|(at, _)| at).collect();
    }

    /// An own action stands in it as it was. The menu of all actions follows
    /// the config instead.
    pub(super) fn has_old_actions(&self) -> bool {
        self.acting.is_none() && self.choices.iter().any(|choice| own_action(choice).is_some())
    }

    /// One step back. `false` when there is none, so that the menu closes.
    pub(super) fn go_back(&mut self) -> bool {
        if let Some(acting) = self.acting.as_mut().filter(|acting| acting.editor.is_some()) {
            acting.editor = None;
        } else if self.text.is_empty() {
            return false;
        } else {
            self.text.clear();
            self.find();
        }
        true
    }

    /// There are other choices now. The user stays on the one that they are on.
    /// With `below`, nothing moves: what is new goes to the end, also after what
    /// belongs there, because the user may be about to press a row.
    fn renew(&mut self, mut now: Vec<Choice>, below: bool) {
        let (at, had) = (self.at, self.choice().map(Choice::id));
        if below {
            let known = self.choices.iter().map(Choice::id).collect::<Vec<_>>();
            now.retain(|choice| !known.contains(&choice.id()));
            self.choices.append(&mut now);
        } else {
            self.choices = now;
        }
        self.find();
        let same = self.shown.iter().position(|&at| Some(self.choices[at].id()) == had);
        self.at = same.unwrap_or(at.min(self.shown.len().saturating_sub(1)));
    }
}

impl Shell {
    pub(super) fn menu(&mut self) -> Option<&mut Menu> {
        match &mut self.overlay {
            Some(Overlay::Menu(menu)) => Some(menu),
            _ => None,
        }
    }

    pub(super) fn show_menu(&mut self, menu: Menu, window: &mut Window, cx: &mut Context<Self>) {
        self.show_overlay(Overlay::Menu(Box::new(menu)), window, cx);
    }

    pub(super) fn menu_key(
        &mut self,
        command: Option<Command>,
        keystroke: &Keystroke,
        chord: &Chord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.menu() else { return };
        let count = menu.shown.len();
        if !matches!(command, Some(Command::NextPane | Command::PreviousPane)) {
            let tool = menu.tool.take().and_then(|at| menu.stops().into_iter().nth(at));
            if let Some(tool) = tool {
                match command {
                    Some(Command::MenuPick | Command::Press) => {
                        return self.do_action(tool.does, window, cx);
                    }
                    _ => {}
                }
            }
        }
        let Some(menu) = self.menu() else { return };
        match command {
            Some(Command::NextPane | Command::PreviousPane) => {
                menu.next_stop(if command == Some(Command::NextPane) { 1 } else { -1 });
                let at = menu.at;
                self.overlay_scroll.scroll_to_item(at);
            }
            Some(edge @ (Command::PageUp | Command::PageDown | Command::First | Command::Last)) => {
                /// About as many as show at once.
                const PAGE: usize = 12;
                let last = count.saturating_sub(1);
                menu.at = match edge {
                    Command::PageUp => menu.at.saturating_sub(PAGE),
                    Command::PageDown => (menu.at + PAGE).min(last),
                    Command::First => 0,
                    _ => last,
                };
                let at = menu.at;
                self.overlay_scroll.scroll_to_item(at);
            }
            Some(Command::MoveUp) if menu.acting.is_some() => {
                let up = menu.choice().map(|choice| tools(&choice.pick)).unwrap_or_default();
                if let Some(up) = up.into_iter().find(|tool| tool.key == Some(Command::MoveUp)) {
                    return self.do_action(up.does, window, cx);
                }
            }
            // It types only where a text has begun.
            Some(Command::Press) if menu.text.is_empty() => {
                let at = menu.at;
                return self.pick_at(at, window, cx);
            }
            Some(Command::MenuUp | Command::MenuDown) if count > 0 => {
                let by = if command == Some(Command::MenuUp) { count - 1 } else { 1 };
                menu.at = (menu.at + by) % count;
                let at = menu.at;
                self.overlay_scroll.scroll_to_item(at);
            }
            Some(Command::MenuPick) => {
                let at = menu.at;
                return self.pick_at(at, window, cx);
            }
            Some(Command::EditEntry) if menu.acting.is_some() => {
                let own = menu.choice().and_then(own_action);
                return match own.map(|own| own.id.clone()) {
                    Some(id) => self.do_action(ActionDo::Edit(Some(id)), window, cx),
                    None => self.say("Only your own actions can be edited here", cx),
                };
            }
            Some(Command::OpenInFile) if menu.acting.is_some() => {
                let action = menu.choice().and_then(action_of).cloned();
                return match action {
                    Some(action) => self.open_action(&action.plugin, &action.id, cx),
                    None => self.say("This is in no file", cx),
                };
            }
            _ if chord.key == "backspace" => {
                menu.text.pop();
                menu.find();
            }
            _ if keys::types(keystroke) => {
                menu.text.push_str(keystroke.key_char.as_deref().unwrap_or_default());
                menu.find();
                self.overlay_scroll.scroll_to_item(0);
            }
            _ => {}
        }
        cx.notify();
    }

    /// Choose the row at this place of a menu.
    pub(super) fn pick_at(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu() else { return };
        let Some(&at) = menu.shown.get(at) else { return };
        let (pick, about) = (menu.choices[at].pick.clone(), menu.about.clone());
        // These change the menu itself.
        if let Pick::Action(what) = pick {
            return self.do_action(what, window, cx);
        }
        self.close(window, cx);
        if self.is_still_about(&pick, &about, window, cx) {
            self.pick(pick, window, cx);
        }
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
            Pick::Many(_) => true,
            Pick::Does(Does::Command(command)) => is_about_items(*command),
            _ => false,
        };
        let list = self.list.read(cx);
        let same = match about {
            [] => true,
            [one] => self.about(cx).is_some_and(|item| item.id == *one) && self.many.is_empty(),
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
        self.say("The list changed meanwhile, so nothing was done", cx);
        false
    }

    /// The menu for all selected items.
    pub(super) fn show_many(
        &mut self,
        place: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ui = Ui::get(cx);
        let acts = self.common.iter().map(|action| {
            let choice = Choice::of(Does::action(action.clone(), None), ui);
            Choice { pick: Pick::Many(Arc::new(action.clone())), ..choice }
        });
        let own = [Command::CopyPath, Command::EditTags, Command::Hide];
        let mut own = own.map(|command| Choice::of(command, ui)).to_vec();
        own.push(Choice::new("\u{f00d}", "Select only one", Pick::One));
        let choices = parts([acts.collect(), own]);
        let about = self.list.read(cx).chosen_ids();
        let title = format!("{} items", self.many.len());
        self.show_menu(Menu { about, place, ..Menu::new(title, choices) }, window, cx);
    }

    // ------------------------------------------------------------- actions

    pub(super) fn show_actions(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.many.is_empty() {
            return self.show_many(None, window, cx);
        }
        let Some(item) = self.target.clone() else {
            return self.say("Nothing is selected", cx);
        };
        let catalog = self.host.catalog();
        let above = catalog.get(&item.id).and_then(|entry| entry.item.above.last());
        let title = match above {
            Some(above) => format!("{above} / {}", item.name),
            None => item.name.clone(),
        };
        // The files of its project can say something else by now.
        self.host.learn(&item);
        let choices = self.action_choices(&item, false, cx);
        let acting = Acting { item, show_hidden: false, editor: None, scroll: ScrollHandle::new() };
        let menu = Menu { acting: Some(acting), ..Menu::new(title, choices) };
        self.show_menu(menu, window, cx);
    }

    fn action_choices(
        &self,
        item: &Arc<Item>,
        show_hidden: bool,
        cx: &Context<Self>,
    ) -> Vec<Choice> {
        let all = self.host.all_actions(item);
        let count = all.iter().filter(|(_, hidden)| *hidden).count();
        let all = all.into_iter().filter(|(_, hidden)| !hidden || show_hidden);
        let mut choices = all
            .map(|(action, hidden)| {
                let own = action.plugin == user::ID;
                let does = Does::action(action.clone(), Some(Arc::clone(item)));
                let mut choice = Choice::of(does, Ui::get(cx));
                let row = &mut choice.row;
                row.icon = row.icon.take().or_else(|| sign("\u{f0e7}"));
                row.about = match (hidden, own) {
                    (true, _) => "hidden".into(),
                    (_, true) => "yours".into(),
                    _ => action.hint.clone().into(),
                };
                row.faint = hidden;
                if hidden {
                    choice.pick = Pick::Action(ActionDo::Hide(action, false));
                }
                choice
            })
            .collect::<Vec<_>>();
        if count > 0 {
            let mut hidden = Choice::new("\u{f070}", "", Pick::Action(ActionDo::ShowHidden));
            hidden.row.about = format!("Hidden actions ({count})").into();
            choices.push(hidden);
        }
        let add = Pick::Action(ActionDo::Edit(None));
        let mut add = Choice::new("\u{f067}", "Add an action", add);
        (add.row.line, add.row.quiet) = (true, true);
        choices.push(add);
        choices
    }

    /// Other actions, or others of them are hidden.
    pub(super) fn refresh_action_menu(&mut self, below: bool, cx: &mut Context<Self>) {
        let acting = self.menu().and_then(|menu| menu.acting.as_ref());
        let Some((item, hidden)) = acting.map(|one| (Arc::clone(&one.item), one.show_hidden))
        else {
            return;
        };
        let now = self.action_choices(&item, hidden, cx);
        if let Some(menu) = self.menu() {
            menu.renew(now, below);
        }
        cx.notify();
    }

    /// Change what the menu of actions shows, or one of the actions.
    pub fn do_action(&mut self, what: ActionDo, window: &mut Window, cx: &mut Context<Self>) {
        match what {
            ActionDo::Shortcut(action) => {
                let menu = self.menu().and_then(|menu| menu.acting.as_ref());
                let item = menu.map(|acting| Arc::clone(&acting.item));
                self.record_shortcut(&action, item.as_deref(), window, cx);
            }
            ActionDo::Edit(id) => self.edit_action(id.as_deref(), window, cx),
            ActionDo::ShowHidden => {
                if let Some(acting) = self.menu().and_then(|menu| menu.acting.as_mut()) {
                    acting.show_hidden = !acting.show_hidden;
                }
                self.refresh_action_menu(false, cx);
            }
            ActionDo::Hide(action, hide) => {
                self.override_action("Actions in the menu", &action, |one| one.hide = hide, cx);
            }
            ActionDo::MoveUp(action) => {
                let choices = self.menu().map(|menu| menu.choices.as_slice()).unwrap_or_default();
                let shown = choices.iter().filter_map(|choice| match &choice.pick {
                    Pick::Does(Does::Action(action, _)) => Some(action),
                    _ => None,
                });
                let before = shown.take_while(|one| !one.is(&action)).last();
                let rank = before.map_or(action.rank + 10, |one| one.rank + 1);
                let what = "Order of the actions";
                self.override_action(what, &action, |one| one.rank = Some(rank), cx);
            }
        }
    }

    /// Open what an action comes from: its entry in the config, or the manifest
    /// of its plugin.
    fn open_action(&mut self, plugin: &str, id: &str, cx: &mut Context<Self>) {
        let own = self.config.actions.iter().position(|one| plugin == user::ID && one.id == id);
        let spot = match own {
            Some(at) => Spot::config(["actions", &at.to_string()]),
            None => Spot::plugin(plugin, &self.host),
        };
        if own.is_none() && !matches!(spot, Spot::Manifest(_)) {
            return self.say("It is built in, so no file has it", cx);
        }
        self.open_spot(&spot, cx);
    }

    /// The menu hears of it as of every change of the config.
    fn override_action(
        &mut self,
        what: &str,
        action: &Action,
        change: impl FnOnce(&mut ActionOverride),
        cx: &mut Context<Self>,
    ) {
        let key = action.name().to_string();
        let result = self.host.adjust(what, "action_overrides", |config: &Config| {
            let mut all = config.action_overrides.clone();
            let one = all.entry(key.clone()).or_default();
            change(one);
            if !one.hide && one.rank.is_none() {
                all.remove(&key);
            }
            Ok(json!(all))
        });
        self.check(result, cx);
    }

    /// The editor in the place of the menu, for the action with this id or for a
    /// new one.
    fn edit_action(&mut self, id: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        let edit = Edit::action(&self.host.config(), id);
        let (host, known) = (Arc::clone(&self.host), Shared::clone(&self.known));
        let Some(acting) = self.menu().and_then(|menu| menu.acting.as_mut()) else { return };
        let (item, scroll) = (Some(Arc::clone(&acting.item)), acting.scroll.clone());
        let editor = cx.new(|cx| Editor::new(host, known, edit, item, scroll, window, cx));
        // They stand in the footer of the dialog.
        editor.update(cx, |editor, _| editor.has_buttons = false);
        let events = cx.subscribe_in(&editor, window, Self::on_action_editor);
        acting.editor = Some((editor, events));
        self.apply_focus(window, cx);
        cx.notify();
    }

    fn on_action_editor(
        &mut self,
        _: &Entity<Editor>,
        event: &EditorEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            EditorEvent::Tell(SettingsEvent::Do(effect)) => self.perform(effect.clone(), cx),
            EditorEvent::Tell(SettingsEvent::Say(text)) => self.say(text.clone(), cx),
            EditorEvent::Saved(_) | EditorEvent::Removed | EditorEvent::Closed => {
                let Some(menu) = self.menu() else { return };
                if let Some(acting) = &mut menu.acting {
                    acting.editor = None;
                }
                if !matches!(event, EditorEvent::Closed) {
                    menu.text.clear();
                    self.refresh_action_menu(false, cx);
                }
                if let (EditorEvent::Saved(id), Some(menu)) = (event, self.menu()) {
                    let id = format!("{}/{id}", user::ID);
                    let is = |at: &usize| menu.choices[*at].id() == id;
                    menu.at = menu.shown.iter().position(is).unwrap_or(menu.at);
                }
            }
            // An action leads nowhere else.
            EditorEvent::Focus
            | EditorEvent::Tell(_)
            | EditorEvent::Sources
            | EditorEvent::Keys(_) => {}
            EditorEvent::InFile => {
                let editor = self.menu().and_then(|menu| menu.editor().cloned());
                let edit = editor.map(|editor| editor.read(cx).edit.clone());
                match edit.as_ref().and_then(|edit| edit.action_id()) {
                    Some(id) => self.open_action(user::ID, id, cx),
                    None => self.say("It is in no file yet", cx),
                }
            }
        }
        self.apply_focus(window, cx);
        cx.notify();
    }
}
