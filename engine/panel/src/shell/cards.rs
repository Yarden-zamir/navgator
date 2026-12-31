//! The cards that lie above the panes.

use super::{
    form::recorder,
    runs::{told, Job},
    Failure, Menu, Shell,
};
use crate::{
    choice::{self, ActionDo, Pick},
    components::{
        glyph, keycap, menu, problem_card, spinner, tip, Button, Dialog, Kind, MenuRow, ROW,
    },
    preview,
    theme::{dots, Palette, Shapes},
    ui::{Does, Ui},
};
use gpui::{
    anchored, div, prelude::*, px, rems, AnyElement, App, ClickEvent, Context, CursorStyle, Div,
    MouseButton, SharedString, Window,
};
use navgator_core::{
    command::{Bound, Chord, Command, Where},
    user,
};
use std::{collections::BTreeMap, rc::Rc};

/// What some keys do, and the keys.
type KeyLine = (String, Vec<Chord>);

/// Between a menu at the pointer and the edge of the window.
const EDGE: f32 = 6.;

/// The button that goes back, with the word that fits the dialog.
pub(super) fn leave(label: &'static str) -> Button {
    Button::of(Command::Back, Kind::Plain).label(label).icon(None)
}

impl Shell {
    /// The rows of a menu, in a dialog and at the pointer.
    fn menu_rows(&self, open: &Menu, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let shown = open.shown.iter().map(|&at| &open.choices[at]);
        let row = |choice: &choice::Choice| {
            let mut row = choice.row.clone();
            if let Pick::Does(does) = &choice.pick {
                // Held modifiers choose between its keys.
                row.key = ui.key(does);
            }
            row
        };
        let rows = shown.map(row).collect::<Vec<MenuRow>>();
        let empty = match open.choices.is_empty() {
            true => "There is nothing to choose here".to_string(),
            false => format!("Nothing matches {}", open.text),
        };
        let this = cx.weak_entity();
        let tools = |index: usize| {
            open.acting.as_ref()?;
            let pick = &open.choices[open.shown[index]].pick;
            Some(self.action_tools(index, pick, index == open.at, ui, cx))
        };
        menu(&rows, open.at, empty, &self.overlay_scroll, ui, tools, move |at, window, cx| {
            let _ = this.update(cx, |this, cx| this.pick_at(at, window, cx));
        })
    }

    /// The buttons of a row in the menu of actions: change an own one, or move
    /// and hide one of a plugin.
    fn action_tools(
        &self,
        index: usize,
        pick: &Pick,
        selected: bool,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let quiet = palette.quiet(selected);
        let (action, hidden) = match pick {
            Pick::Does(Does::Action(action, _)) => (&**action, false),
            Pick::Action(ActionDo::Hide(action, _)) => (action, true),
            _ => return div().into_any_element(),
        };
        let tools = if action.plugin == user::ID {
            let edit = ActionDo::Edit(Some(action.id.clone()));
            let key = ActionDo::Shortcut(action.clone());
            vec![
                ("\u{f11c}", "A key for it in every app", None, key),
                ("\u{f044}", "Edit action", Some(Command::EditEntry.into()), edit),
            ]
        } else if hidden {
            vec![("\u{f06e}", "Show again", None, ActionDo::Hide(action.clone(), false))]
        } else {
            let up = ActionDo::MoveUp(action.clone());
            let hide = ActionDo::Hide(action.clone(), true);
            let key = ActionDo::Shortcut(action.clone());
            vec![
                ("\u{f11c}", "A key for it in every app", None, key),
                ("\u{f062}", "Move up", None, up),
                ("\u{f070}", "Hide action", None, hide),
            ]
        };
        let tool = |(sign, name, key, what): (&'static str, _, _, ActionDo)| {
            div()
                .id((sign, index))
                .px(rems(0.25))
                .rounded(palette.corner())
                .code()
                .small(ui)
                .text_color(quiet)
                .cursor(CursorStyle::PointingHand)
                .hover(move |style| style.bg(palette.accent).text_color(palette.accent_ink))
                .tooltip(tip(name, key))
                .child(sign)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.do_action(what.clone(), window, cx);
                }))
        };
        div()
            .flex_none()
            .across(0.1)
            .when(!selected && !hidden, |tools| {
                tools.invisible().group_hover(ROW, |style| style.visible())
            })
            .children(tools.into_iter().map(tool))
            .into_any_element()
    }

    pub(super) fn menu_card(&self, open: &Menu, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        if let (Some(acting), Some(editor)) = (&open.acting, open.editor()) {
            let title = if editor.read(cx).edit.is_new() { "New action" } else { "Edit action" };
            let page = div()
                .id("action-editor")
                .flex_shrink(1.)
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&acting.scroll)
                .p(rems(0.9))
                .child(editor.clone());
            let card = Dialog::new(title, 42.).note(open.title.clone()).child(page);
            return card.footer(editor.read(cx).buttons(editor)).into_any_element();
        }
        let edit = ui.keymap.chord(Command::EditEntry).filter(|_| open.acting.is_some());
        let palette = ui.palette;
        Dialog::new(open.title.clone(), if open.acting.is_some() { 36. } else { 32. })
            .note(edit.map(|key| format!("{} edit", key.signs())).unwrap_or_default())
            // A short list is faster to read than to search.
            .child(div().when(open.choices.len() > 6 || !open.text.is_empty(), |line| {
                let text = match open.text.as_str() {
                    "" => div().text_color(palette.muted).child("Type to find"),
                    text => div().child(format!("{text}▏")),
                };
                line.flex_none()
                    .px(rems(0.8))
                    .h(rems(2.))
                    .across(0.4)
                    .border_b_1()
                    .border_color(palette.hairline)
                    .child(glyph("\u{f002}", ui).text_color(palette.muted))
                    .child(text)
            }))
            .child(self.menu_rows(open, ui, cx))
            .into_any_element()
    }

    /// A menu at the pointer. Nothing gets dark, and a click beside it closes it.
    pub(super) fn context_card(
        &self,
        open: &Menu,
        ui: &Ui,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let head = match open.text.as_str() {
            "" => open.title.clone(),
            text => format!("{text}▏").into(),
        };
        let card = div()
            .id("context")
            .occlude()
            .card(&ui.palette)
            .w(rems(19.))
            // In a low window the list scrolls.
            .max_h(window.viewport_size().height - px(EDGE * 2.))
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(div().flex_none().px(rems(0.8)).pt(rems(0.35)).truncate().quiet(ui).child(head))
            .child(self.menu_rows(open, ui, cx));
        let away = |window: &mut Window, cx: &mut App| Ui::run(&Command::Back.into(), window, cx);
        div()
            .id("context-scrim")
            .cover()
            .occlude()
            .on_click(move |_, window, cx| away(window, cx))
            .on_mouse_down(MouseButton::Right, move |_, window, cx| away(window, cx))
            .child(
                anchored()
                    .position(open.place.unwrap_or_default())
                    .snap_to_window_with_margin(px(EDGE))
                    .child(card),
            )
            .into_any_element()
    }

    /// What cannot be undone, for one item or for several.
    pub(super) fn confirm_card(&self, jobs: &[Job], cx: &mut Context<Self>) -> AnyElement {
        let label = jobs[0].action.label.clone();
        let (width, note, yes) = match jobs {
            [job] => (30., job.name(), label.clone()),
            _ => (34., format!("{} items", jobs.len()), format!("{label}: all {}", jobs.len())),
        };
        Dialog::new(label, width)
            .note(note)
            .child(
                div()
                    .id("confirm")
                    .p(rems(0.9))
                    .overflow_y_scroll()
                    .track_scroll(&self.overlay_scroll)
                    .down(0.25)
                    .children(told(jobs)),
            )
            .footer(div().flex_1())
            .footer(leave("Cancel"))
            .footer(
                Button::of(Command::Confirm, Kind::Danger)
                    .label(yes)
                    .icon(None)
                    .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
            )
            .into_any_element()
    }

    pub(super) fn progress_card(
        &self,
        id: u64,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        /// Older lines are out of sight.
        const LINES: usize = 12;
        let run = self.runs.get(&id)?;
        let first = run.tasks.first()?;
        let all = run.tasks.len();
        let (note, says) = if all > 1 {
            let done = div().text_size(rems(ui.size.text));
            (format!("{all} items"), done.child(format!("{} of {all} done", run.done())))
        } else {
            let said = &first.messages[first.messages.len().saturating_sub(LINES)..];
            let lines = div().rest().code().small(ui);
            let lines = lines.when(said.is_empty(), |lines| lines.child("Working"));
            (first.job.name(), lines.children(said.iter().map(|line| div().child(line.clone()))))
        };
        let stop = Button::new("stop", "Stop", Kind::Plain)
            .on_click(cx.listener(|this, _, window, cx| this.stop_shown(window, cx)));
        let body = div().p(rems(0.9)).flex().gap(rems(0.6)).child(spinner("progress", cx));
        let card = Dialog::new(first.job.action.label.clone(), 34.)
            .note(note)
            .child(body.child(says))
            .footer(div().flex_1())
            .footer(stop)
            .footer(leave("Go on without me"));
        Some(card.into_any_element())
    }

    pub(super) fn failure_card(
        &self,
        failure: &Failure,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (this, jobs, together) = (cx.weak_entity(), failure.again.clone(), failure.together);
        let again = (!jobs.is_empty()).then(|| {
            Box::new(move |window: &mut Window, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    this.close(window, cx);
                    this.try_again(jobs.clone(), together, window, cx);
                });
            }) as Box<dyn Fn(&mut Window, &mut App)>
        });
        let body = div().id("problem").p(rems(0.8)).overflow_y_scroll();
        let body = body.track_scroll(&self.overlay_scroll);
        let card = problem_card(&failure.problem, failure.item.as_ref(), again, ui);
        Dialog::new("That did not work", 38.).child(body.child(card)).into_any_element()
    }

    /// Every theme in its own colors and shapes. The page behind shows the
    /// selected one.
    /// Waits for the key.
    pub(super) fn record_card(&self, name: &str, ui: &Ui) -> AnyElement {
        let page = div()
            .p(rems(1.2))
            .down(0.5)
            .items_center()
            .child(div().text_size(rems(1.2)).child("Press the new key"))
            .child(div().quiet(ui).child("With Command, Control or Option, or a function key"));
        Dialog::new(name.to_string(), 30.)
            .note("It works in every app")
            .child(page)
            .footer(div().flex_1())
            .footer(leave("Never mind"))
            .into_any_element()
    }

    pub(super) fn themes_card(
        &self,
        selected: usize,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let tiles = self.themes.all.iter().enumerate().map(|(index, theme)| {
            let on = index == selected;
            div()
                .id(("theme", index))
                .w(rems(11.6))
                .p(rems(0.4))
                .down(0.35)
                .border_2()
                .border_color(if on { palette.accent } else { gpui::transparent_black() })
                .rounded(palette.card_corner())
                .cursor(CursorStyle::PointingHand)
                .when(!on, |tile| tile.hover(move |style| style.bg(palette.raised)))
                .child(sample(&Palette::new(theme, palette.dark)))
                .child(div().font_weight(palette.strong()).child(theme.name.clone()))
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.use_theme(index, window, cx);
                }))
        });
        let tiles = div().id("themes").overflow_y_scroll().p(rems(0.6)).children(tiles);
        let about = self.themes.all.get(selected).map(|theme| theme.about.clone());
        Dialog::new("Themes", 62.)
            .note(about.unwrap_or_default())
            .child(tiles.flex().flex_wrap().gap(rems(0.2)))
            .footer(self.modes(ui, cx))
            .footer(div().flex_1())
            .footer(leave("Keep the old one"))
            .footer(
                Button::of(Command::MenuPick, Kind::Primary).label("Use it").icon(None).on_click(
                    cx.listener(move |this, _, window, cx| this.use_theme(selected, window, cx)),
                ),
            )
            .into_any_element()
    }

    /// Light or dark, for the dialog of the themes.
    fn modes(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let all = choice::modes(self.config.look.mode);
        let on = all.iter().position(|choice| choice.row.on).unwrap_or(0);
        let labels = all.iter().map(|choice| choice.row.label.clone()).collect::<Vec<_>>();
        let this = cx.weak_entity();
        segments(100, &labels, Some(on), None, ui, move |by, window, cx| {
            let pick = all[(on as isize + by) as usize].pick.clone();
            let _ = this.update(cx, |this, cx| this.pick(pick, window, cx));
        })
    }

    /// What the actions with a key are called, by their ids.
    fn action_names(&self) -> BTreeMap<String, String> {
        let brought = self.host.brings().into_values().flat_map(|brings| brings.actions);
        // Those of the config are known also when they are for other items.
        let own = self.config.actions.iter().filter(|one| !one.label.is_empty());
        let own = own.map(|one| (one.id.clone(), one.label.clone()));
        let here = self.actions.iter().map(|one| (one.id.clone(), one.label.clone()));
        brought.chain(own).chain(here).collect()
    }

    /// Every key with what it does, by the place where it works.
    pub fn listed_keys(&self, cx: &App) -> Vec<(&'static str, Vec<KeyLine>)> {
        let names = self.action_names();
        let keymap = &Ui::get(cx).keymap;
        let places =
            [Where::Always, Where::List, Where::Preview, Where::Menu, Where::Form, Where::Settings];
        let lines = |place| {
            // One line per command, with all of its keys.
            let mut lines: Vec<KeyLine> = Vec::new();
            for (_, chord, bound) in keymap.all().filter(|(at, ..)| *at == place) {
                let name = match bound {
                    // The first and the last one say it for all.
                    Bound::Command(Command::Tab1 | Command::Tab9) => {
                        "Go to a preview by its number"
                    }
                    Bound::Command(command) if Command::TABS.contains(command) => continue,
                    Bound::Command(command) => command.title(),
                    Bound::Action(id) => names.get(id).unwrap_or(id),
                    Bound::Off => continue,
                };
                match lines.iter_mut().find(|(have, _)| *have == name) {
                    Some((_, chords)) => chords.push(chord.clone()),
                    None => lines.push((name.to_string(), vec![chord.clone()])),
                }
            }
            if place == Where::Preview {
                let parse = |key: &&str| key.parse().expect("a key");
                let own = preview::KEYS.iter();
                lines.extend(
                    own.map(|(name, keys)| (name.to_string(), keys.iter().map(parse).collect())),
                );
            }
            lines.sort_by(|(left, _), (right, _)| left.cmp(right));
            (recorder::place(place), lines)
        };
        places.into_iter().map(lines).collect()
    }

    pub(super) fn keys_card(&self, ui: &Ui, cx: &App) -> AnyElement {
        let line = |(name, chords): KeyLine| {
            div()
                .across(0.3)
                .text_size(rems(ui.size.small + 0.04))
                .child(div().rest().truncate().child(name))
                .children(chords.iter().map(|key| keycap(key, false, ui)))
        };
        let groups = self.listed_keys(cx).into_iter().map(|(name, lines)| {
            let title = div().font_weight(ui.palette.strong()).text_color(ui.palette.accent);
            let group = div().w(rems(18.5)).down(0.22).child(title.child(name));
            group.children(lines.into_iter().map(line))
        });
        let page = div().id("keys").overflow_y_scroll().track_scroll(&self.overlay_scroll);
        Dialog::new("Keys", 62.)
            .note("hold ⌘, ⌥ or ⌃ to see them in place")
            .child(page.p(rems(0.9)).flex().flex_wrap().gap(rems(1.4)).children(groups))
            .into_any_element()
    }
}

/// A click on a part of something that has clicks of its own.
pub(super) fn click(
    does: impl Fn(&mut Window, &mut App) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window, cx| {
        cx.stop_propagation();
        does(window, cx);
    }
}

/// A few values side by side. `turn` gets how far the click is from the value
/// that holds now.
pub(super) fn segments(
    id: usize,
    labels: &[SharedString],
    now: Option<usize>,
    wide: Option<f32>,
    ui: &Ui,
    turn: impl Fn(isize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let palette = ui.palette;
    let turn = Rc::new(turn);
    let part = |(index, label): (usize, &SharedString)| {
        let turn = Rc::clone(&turn);
        let (by, on) = (index as isize - now.unwrap_or(0) as isize, Some(index) == now);
        div()
            .id((SharedString::from(format!("segment-{id}")), index))
            .h(rems(1.7))
            .px(rems(0.65))
            .flex()
            .items_center()
            .text_size(rems(ui.size.small + 0.04))
            .border(palette.edge())
            .border_color(palette.line)
            .when(index > 0, |part| part.ml(-palette.edge()))
            .when(index == 0, |part| part.rounded_l(palette.corner()))
            .when(index + 1 == labels.len(), |part| part.rounded_r(palette.corner()))
            .cursor(CursorStyle::PointingHand)
            .when_some(wide, |part, wide| part.w(rems(wide)).justify_center())
            .map(|part| match on {
                true => part.bg(palette.select).text_color(palette.select_ink).bold(),
                false => part.hover(move |style| style.bg(palette.raised)),
            })
            .child(label.clone())
            .on_click(click(move |window, cx| {
                if !on {
                    turn(by, window, cx);
                }
            }))
    };
    div().flex().children(labels.iter().enumerate().map(part)).into_any_element()
}

/// A small page in the colors and shapes of a theme.
pub(super) fn sample(palette: &Palette) -> Div {
    let row = |name: &'static str| div().relative().pad(0.5, 0.1).truncate().child(name);
    let mark = div().absolute().left_0().top_0().bottom_0().w(px(palette.mark.min(4.)));
    let selected = row("lantern").bg(palette.select).text_color(palette.select_ink);
    let words = div()
        .pad(0.5, 0.2)
        .flex()
        .gap(rems(0.4))
        .child(div().text_color(palette.accent).child("accent"))
        .child(div().text_color(palette.muted).child("quiet"));
    let card = div()
        .relative()
        .outlined(palette)
        .bg(palette.surface)
        .when(palette.cards, |card| {
            card.shadow(palette.hard_shadow(palette.shadow_offset, palette.shade))
        })
        .overflow_hidden()
        .child(row("ferry-times"))
        .child(selected.child(mark.bg(palette.accent)))
        .child(row("tidepool").bg(palette.stripe))
        .child(words);
    div()
        .relative()
        .overflow_hidden()
        .p(rems(0.5))
        .bg(palette.canvas)
        .border_1()
        .border_color(palette.line)
        .rounded(palette.corner())
        .font_family(palette.sans())
        .text_color(palette.ink)
        .text_size(rems(0.8))
        .when(palette.cards, |page| page.child(dots(*palette).cover()))
        .child(card)
}
