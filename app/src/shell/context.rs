//! The menu at the pointer: what can be done with the thing below it.

use super::{menu::parts, Menu, PaneId, Shell};
use crate::{
    choice::{Choice, Pick, TabDo},
    context::Spot,
    preview::rows::To,
    ui::{Does, Ui},
};
use gpui::{Context, Pixels, Point, SharedString, Window};
use navgator_core::{command::Command, doc::Link, item::kind, plugin::Effect};
use std::sync::Arc;

/// More of them are behind "Actions".
const FIRST: usize = 6;

type Titled = (SharedString, Vec<Choice>);

fn filter(icon: &str, label: String, off: Option<&str>, on: Option<String>) -> Choice {
    Choice::new(icon, label, Pick::Filter { off: off.map(str::to_string), on })
}

fn copy(what: &str, text: &str) -> Choice {
    Choice::new("\u{f0c5}", format!("Copy the {what}"), Pick::Copy(text.to_string()))
}

fn address(url: &str) -> Vec<Choice> {
    let open = Pick::Effect(Effect::OpenUrl(url.to_string()));
    vec![Choice::new("\u{f08e}", "Open in the browser", open), copy("address", url)]
}

fn commands<const N: usize>(all: [Command; N], ui: &Ui) -> Vec<Choice> {
    all.map(|command| Choice::of(command, ui)).to_vec()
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
        if *spot == Spot::Item {
            // The pointer is on the selected item, not on the pinned one.
            if place.is_some() && self.about_pinned(cx).is_some() {
                self.focus(PaneId::List, window, cx);
            }
            if !self.many.is_empty() {
                return self.show_many(place, window, cx);
            }
        }
        let item = self.about(cx).filter(|_| matches!(spot, Spot::Item | Spot::Tag(_)));
        let about = item.map(|item| item.id.clone()).into_iter().collect();
        let (title, choices) = self.context(spot, cx);
        if !choices.is_empty() {
            self.show_menu(Menu { about, place, ..Menu::new(title, choices) }, window, cx);
        }
    }

    /// The menu for what the keyboard is on.
    pub(super) fn context_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let spot = match self.pane {
            PaneId::List => Some(self.list.read(cx).item().map_or(Spot::List, |_| Spot::Item)),
            _ if self.about_row(cx).is_some() => Some(Spot::Item),
            pane => self.preview_of(pane).read(cx).spot(),
        };
        if let Some(spot) = spot {
            self.show_context(&spot, None, window, cx);
        }
    }

    fn context(&self, spot: &Spot, cx: &Context<Self>) -> Titled {
        let ui = Ui::get(cx);
        match spot {
            Spot::Item => self.item_context(ui).unwrap_or_else(|| self.context(&Spot::List, cx)),
            Spot::List => {
                let order = commands([Command::Sort, Command::Group], ui);
                let folds = commands([Command::UnfoldAll, Command::FoldAll], ui);
                let app = commands([Command::Refresh, Command::Sources, Command::Settings], ui);
                ("The list".into(), parts([order, folds, app]))
            }
            Spot::Chip(term) => {
                let (label, other) = match term.strip_prefix('!') {
                    Some(only) => (format!("Only {only}"), only.to_string()),
                    None => (format!("Leave out {term}"), format!("!{term}")),
                };
                let turn = filter("\u{f0ec}", label, Some(term), Some(other));
                let remove = filter("\u{f00d}", "Remove this filter".into(), Some(term), None);
                (term.clone().into(), vec![turn, remove])
            }
            Spot::Tag(name) => {
                let tag = format!("#{name}");
                let only = filter("\u{f0b0}", format!("Only {tag}"), None, Some(tag.clone()));
                let without = Some(format!("!{tag}"));
                let without = filter("\u{f070}", format!("Leave out {tag}"), None, without);
                let edit = commands([Command::EditTags], ui);
                (tag.into(), parts([vec![only, without], edit]))
            }
            Spot::Tab { below, key } => {
                let pane = if *below { PaneId::Below } else { PaneId::Preview };
                self.tab_context(pane, key, cx).unwrap_or_default()
            }
            Spot::Link(link, text, item) => {
                let mut choices = match link {
                    Link::Url(url) => address(url),
                    Link::Item(id) => {
                        vec![Choice::new("\u{f061}", "Go to it in the list", Pick::Go(id.clone()))]
                    }
                    Link::Action(action) => {
                        vec![Choice::of(
                            Does::action((**action).clone(), Some(Arc::clone(item))),
                            ui,
                        )]
                    }
                };
                choices.push(copy("text", text));
                (text.clone().into(), choices)
            }
            Spot::Text(text, what) => (text.clone().into(), vec![copy(what, text)]),
            Spot::Site(url) => {
                (url.clone().into(), parts([address(url), commands([Command::ForgetSites], ui)]))
            }
        }
    }

    fn item_context(&self, ui: &Ui) -> Option<Titled> {
        let target = self.target.as_ref()?;
        let first = self.actions.iter().take(FIRST);
        let does = |action| Does::action(action, Some(Arc::clone(target)));
        let mut acts = first.map(|one| Choice::of(does(one.clone()), ui)).collect::<Vec<_>>();
        let mut all = Choice::of(Command::Actions, ui);
        all.row.label = "All actions".into();
        acts.push(all);
        let (path, page) = (target.path.is_some(), target.url.is_some());
        let places = [
            (path || page).then_some(Command::CopyPath),
            page.then_some(Command::OpenPage),
            Some(Command::Create),
        ];
        let places = places.into_iter().flatten().map(|one| Choice::of(one, ui)).collect();
        let marks = match target.kind.as_str() {
            kind::GROUP | kind::SHELF => Vec::new(),
            _ => {
                commands([Command::EditTags, Command::EditNote, Command::Rename, Command::Hide], ui)
            }
        };
        Some((target.name.clone().into(), parts([acts, places, marks])))
    }

    fn tab_context(&self, pane: PaneId, key: &str, cx: &Context<Self>) -> Option<Titled> {
        let ui = Ui::get(cx);
        let preview = self.preview_of(pane).read(cx);
        let shown = preview.shown();
        let at = shown.iter().position(|have| have == key)?;
        let id = preview.item.as_ref()?.id.clone();
        let tab = |icon: &str, label: &str, what: TabDo| {
            Choice::new(icon, label.to_string(), Pick::Tab(pane, id.clone(), key.into(), what))
        };
        let below = pane == PaneId::Below;
        // While something is pinned, the rows are not those of the config.
        let free = self.pinned(cx).is_none();
        let mut moves = Vec::new();
        if free {
            if let Some(before) = at.checked_sub(1) {
                let to = To::Before(shown[before].clone());
                moves.push(tab("\u{f060}", "Move left", TabDo::Move(to)));
            }
            if let Some(after) = shown.get(at + 1) {
                let to = To::After(after.clone());
                moves.push(tab("\u{f061}", "Move right", TabDo::Move(to)));
            }
            let (icon, label) = match below {
                true => ("\u{f062}", "Move to the upper row"),
                false => ("\u{f063}", "Move to the lower row"),
            };
            moves.push(tab(icon, label, TabDo::Move(To::Last { below: !below })));
        }
        let mut pin = Choice::of(Command::Pin, ui);
        pin.pick = tab("", "", TabDo::Pin).pick;
        if below && !free {
            pin.row.label = "Let it go".into();
        } else if !free || preview.tab().as_deref() != Some(key) {
            // The key is for the open tab.
            pin.row.key = None;
        }
        let mut rest = vec![pin, tab("\u{f070}", "Hide this preview", TabDo::Hide)];
        rest.append(&mut commands([Command::AddPreview, Command::WidePreview], ui));
        let reload = vec![tab("\u{f021}", "Reload", TabDo::Reload)];
        Some((preview.title_of(key), parts([reload, moves, rest])))
    }

    pub(super) fn do_tab(
        &mut self,
        pane: PaneId,
        key: &str,
        what: &TabDo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let preview = self.preview_of(pane).clone();
        match what {
            TabDo::Pin if pane == PaneId::Below && self.pinned(cx).is_some() => {
                self.unpin(window, cx);
            }
            TabDo::Pin => {
                if let Some(item) = preview.read(cx).item.clone() {
                    self.keep(item, key.to_string(), window, cx);
                }
            }
            TabDo::Reload => preview.update(cx, |preview, cx| preview.reload_tab(key, cx)),
            TabDo::Move(to) => {
                preview.update(cx, |preview, cx| preview.shift_tab(key, to, true, cx));
            }
            TabDo::Hide => preview.update(cx, |preview, cx| preview.hide_tab(key, cx)),
        }
    }
}
