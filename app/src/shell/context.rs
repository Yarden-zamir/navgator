//! The menu at the pointer: what can be done with the thing below it.

use super::{Menu, Overlay, PaneId, Shell};
use crate::{
    choice::{sign, Choice, Pick, TabDo},
    components::MenuRow,
    context::Spot,
    preview::rows::To,
    ui::Ui,
};
use gpui::{Context, Pixels, Point, SharedString, Window};
use navgator_core::{command::Command, doc::Link, item::kind, plugin::Effect};
use std::sync::Arc;

/// More of them are behind "Actions".
const FIRST: usize = 6;

fn choice(icon: &str, label: impl Into<SharedString>, pick: Pick) -> Choice {
    Choice {
        row: MenuRow {
            icon: sign(icon),
            label: label.into(),
            ..MenuRow::default()
        },
        pick,
    }
}

/// Parts of a menu, with a line between them.
fn parts(parts: impl IntoIterator<Item = Vec<Choice>>) -> Vec<Choice> {
    let mut all = Vec::new();
    for mut part in parts {
        if let Some(first) = part.first_mut() {
            first.row.line = !all.is_empty();
        }
        all.append(&mut part);
    }
    all
}

impl Shell {
    /// `place` is where the pointer is; without it the menu stands in the
    /// middle.
    pub(super) fn show_context(
        &mut self,
        spot: &Spot,
        place: Option<Point<Pixels>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The pointer is on the selected item, not on the pinned one.
        if *spot == Spot::Item && place.is_some() && self.about_pinned(cx).is_some() {
            self.focus(PaneId::List, window, cx);
        }
        if *spot == Spot::Item && !self.many.is_empty() {
            return self.show_many(place, window, cx);
        }
        let about = match spot {
            Spot::Item | Spot::Tag(_) => self.list.read(cx).item().map(|item| item.id.clone()),
            _ => None,
        };
        let (title, choices) = self.context(spot, cx);
        if choices.is_empty() {
            return;
        }
        let menu = Menu {
            title,
            note: SharedString::default(),
            shown: (0..choices.len()).collect(),
            choices,
            text: String::new(),
            at: 0,
            about: about.into_iter().collect(),
            place,
        };
        self.show_overlay(Overlay::Menu(menu), window, cx);
    }

    /// The menu for what the keyboard is on.
    pub(super) fn context_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let spot = match self.pane {
            PaneId::List => {
                let list = self.list.read(cx);
                Some(list.item().map_or(Spot::List, |_| Spot::Item))
            }
            pane => self.preview_of(pane).read(cx).spot(),
        };
        if let Some(spot) = spot {
            self.show_context(&spot, None, window, cx);
        }
    }

    fn context(&self, spot: &Spot, cx: &Context<Self>) -> (SharedString, Vec<Choice>) {
        let ui = Ui::get(cx);
        let command = |command: Command| Choice::command(command, ui);
        let copy =
            |label: String, text: &str| choice("\u{f0c5}", label, Pick::Copy(text.to_string()));
        match spot {
            Spot::Item => {
                let Some(target) = &self.target else {
                    return self.context(&Spot::List, cx);
                };
                let first = self.actions.iter().take(FIRST).cloned();
                let first = first.map(|one| Choice::action(one, Some(Arc::clone(target)), ui));
                let mut acts = first.collect::<Vec<_>>();
                let mut all = command(Command::Actions);
                all.row.label = "All actions".into();
                acts.push(all);
                let mut places = Vec::new();
                if target.path.is_some() || target.url.is_some() {
                    places.push(command(Command::CopyPath));
                }
                if target.url.is_some() {
                    places.push(command(Command::OpenPage));
                }
                places.push(command(Command::Create));
                let marks = [
                    Command::EditTags,
                    Command::EditNote,
                    Command::Rename,
                    Command::Hide,
                ];
                let marks = marks.map(command).to_vec();
                let marks = if target.kind == kind::GROUP {
                    Vec::new()
                } else {
                    marks
                };
                (target.name.clone().into(), parts([acts, places, marks]))
            }
            Spot::List => (
                "The list".into(),
                parts([
                    [Command::Sort, Command::Group].map(command).to_vec(),
                    [Command::UnfoldAll, Command::FoldAll].map(command).to_vec(),
                    [Command::Refresh, Command::Sources, Command::Settings]
                        .map(command)
                        .to_vec(),
                ]),
            ),
            Spot::Chip(term) => {
                let other = term.strip_prefix('!').map_or_else(
                    || (format!("Leave out {term}"), format!("!{term}")),
                    |only| (format!("Only {only}"), only.to_string()),
                );
                let turned = Pick::Filter {
                    off: Some(term.clone()),
                    on: Some(other.1),
                };
                let gone = Pick::Filter {
                    off: Some(term.clone()),
                    on: None,
                };
                (
                    term.clone().into(),
                    vec![
                        choice("\u{f0ec}", other.0, turned),
                        choice("\u{f00d}", "Remove this filter", gone),
                    ],
                )
            }
            Spot::Tag(name) => {
                let filter = |term: String| Pick::Filter {
                    off: None,
                    on: Some(term),
                };
                (
                    format!("#{name}").into(),
                    parts([
                        vec![
                            choice(
                                "\u{f0b0}",
                                format!("Only #{name}"),
                                filter(format!("#{name}")),
                            ),
                            choice(
                                "\u{f070}",
                                format!("Leave out #{name}"),
                                filter(format!("!#{name}")),
                            ),
                        ],
                        vec![command(Command::EditTags)],
                    ]),
                )
            }
            Spot::Tab { below, key } => {
                let pane = if *below {
                    PaneId::Below
                } else {
                    PaneId::Preview
                };
                self.tab_context(pane, key, cx)
            }
            Spot::Link(link, text, item) => {
                let mut choices = Vec::new();
                match link {
                    Link::Url(url) => {
                        let open = Pick::Effect(Effect::OpenUrl(url.clone()));
                        choices.push(choice("\u{f08e}", "Open in the browser", open));
                        choices.push(copy("Copy the address".to_string(), url));
                    }
                    Link::Item(id) => {
                        let go = Pick::Go(id.clone());
                        choices.push(choice("\u{f061}", "Go to it in the list", go));
                    }
                    Link::Action(action) => {
                        let run = Choice::action((**action).clone(), Some(Arc::clone(item)), ui);
                        choices.push(run);
                    }
                }
                choices.push(copy("Copy the text".to_string(), text));
                (text.clone().into(), choices)
            }
            Spot::Text(text, what) => (
                text.clone().into(),
                vec![copy(format!("Copy the {what}"), text)],
            ),
            Spot::Site(url) => {
                let open = Pick::Effect(Effect::OpenUrl(url.clone()));
                (
                    url.clone().into(),
                    parts([
                        vec![
                            choice("\u{f08e}", "Open in the browser", open),
                            copy("Copy the address".to_string(), url),
                        ],
                        vec![command(Command::ForgetSites)],
                    ]),
                )
            }
        }
    }

    fn tab_context(
        &self,
        pane: PaneId,
        key: &str,
        cx: &Context<Self>,
    ) -> (SharedString, Vec<Choice>) {
        let ui = Ui::get(cx);
        let below = pane == PaneId::Below;
        // While something is pinned, the rows are not those of the config.
        let free = self.below.read(cx).pinned().is_none();
        let shown = self.preview_of(pane).read(cx).shown();
        let Some(at) = shown.iter().position(|have| have == key) else {
            return Default::default();
        };
        let Some(item) = &self.preview_of(pane).read(cx).item else {
            return Default::default();
        };
        let does = |what: TabDo| Pick::Tab(pane, item.id.clone(), key.to_string(), what);
        let mut moves = Vec::new();
        if let Some(before) = at.checked_sub(1).filter(|_| free) {
            let to = To::Before(shown[before].clone());
            moves.push(choice("\u{f060}", "Move left", does(TabDo::Move(to))));
        }
        if let Some(after) = shown.get(at + 1).filter(|_| free) {
            let to = To::After(after.clone());
            moves.push(choice("\u{f061}", "Move right", does(TabDo::Move(to))));
        }
        let (icon, label) = match below {
            true => ("\u{f062}", "Move to the upper row"),
            false => ("\u{f063}", "Move to the lower row"),
        };
        let across = To::Last { below: !below };
        if free {
            moves.push(choice(icon, label, does(TabDo::Move(across))));
        }
        let title = self.preview_of(pane).read(cx).title_of(key);
        let reload = choice("\u{f021}", "Reload", does(TabDo::Reload));
        let hide = choice("\u{f070}", "Hide this preview", does(TabDo::Hide));
        let mut pin = Choice::command(Command::Pin, ui);
        pin.pick = does(TabDo::Pin);
        if below && !free {
            pin.row.label = "Let it go".into();
        } else if self.preview_of(pane).read(cx).tab().as_deref() != Some(key) || !free {
            // The key is for the open tab.
            pin.row.key = None;
        }
        let choices = parts([
            vec![reload],
            moves,
            vec![
                pin,
                hide,
                Choice::command(Command::AddPreview, ui),
                Choice::command(Command::WidePreview, ui),
            ],
        ]);
        (title, choices)
    }

    pub(super) fn do_tab(
        &mut self,
        pane: PaneId,
        key: &str,
        what: &TabDo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match what {
            TabDo::Pin if pane == PaneId::Below && self.pinned(cx).is_some() => {
                self.unpin(window, cx);
            }
            TabDo::Pin => {
                if let Some(item) = self.preview_of(pane).read(cx).item.clone() {
                    self.keep(item, key.to_string(), window, cx);
                }
            }
            TabDo::Reload => self
                .preview_of(pane)
                .clone()
                .update(cx, |preview, cx| preview.reload_tab(key, cx)),
            TabDo::Move(to) => self
                .preview_of(pane)
                .clone()
                .update(cx, |preview, cx| preview.shift_tab(key, to, true, cx)),
            TabDo::Hide => self
                .preview_of(pane)
                .clone()
                .update(cx, |preview, cx| preview.hide_tab(key, cx)),
        }
    }
}
