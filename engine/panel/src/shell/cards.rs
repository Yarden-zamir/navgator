//! The cards that lie above the panes.

use super::{
    form::recorder::{self, IN_SETTINGS},
    menu::{tools, Tool},
    runs::{told, Question},
    Failure, Menu, Shell,
};
use crate::{
    choice::{self, Pick},
    components::{
        glyph, keycap, menu, problem_card, ring, segments, spinner, theme_tile, tip, Button,
        Dialog, Kind, MenuRow, ROW,
    },
    preview, setting,
    theme::Shapes,
    ui::Ui,
};
use gpui::{
    anchored, div, prelude::*, px, rems, AnyElement, App, Context, CursorStyle, MouseButton, Window,
};
use navgator_core::command::{Bound, Chord, Command, Where};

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
            let here = index == open.at;
            Some(self.action_tools(index, pick, here, open.tool.filter(|_| here), ui, cx))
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
        at: Option<usize>,
        ui: &Ui,
        cx: &Context<Self>,
    ) -> AnyElement {
        let palette = ui.palette;
        let quiet = palette.quiet(selected);
        let all = tools(pick);
        let hidden = matches!(pick, Pick::Action(_));
        let stops = all.iter().enumerate().filter(|(_, tool)| tool.key.is_none());
        let here = at.and_then(|at| stops.map(|(index, _)| index).nth(at));
        let name = here.map(|at| div().small(ui).child(all[at].name));
        let tool = |(at, Tool { sign, name, key, does: what }): (usize, Tool)| {
            let tool = div()
                .id((sign, index))
                .px(rems(0.25))
                .rounded(palette.corner())
                .code()
                .small(ui)
                .text_color(quiet)
                .cursor(CursorStyle::PointingHand)
                .hover(move |style| style.bg(palette.accent).text_color(palette.accent_ink))
                .tooltip(tip(name, key.map(Into::into)))
                .child(sign)
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.do_action(what.clone(), window, cx);
                }));
            ring(tool, here == Some(at), ui)
        };
        div()
            .flex_none()
            .across(0.1)
            .when(!selected && !hidden, |tools| {
                tools.invisible().group_hover(ROW, |style| style.visible())
            })
            .children(name)
            .children(all.into_iter().enumerate().map(tool))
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
            return card.footer(editor.read(cx).buttons(editor, cx)).into_any_element();
        }
        let palette = ui.palette;
        let own = open.acting.is_some().then(|| {
            let hint = |command, label: &'static str| {
                Button::of(command, Kind::Hint).within(IN_SETTINGS).label(label)
            };
            let all = open.shown.get(open.at).map(|&at| tools(&open.choices[at].pick));
            let all = all.unwrap_or_default();
            let keys = all.iter().filter_map(|tool| Some(hint(tool.key?, tool.name)));
            let more = (all.len() > keys.clone().count()).then(|| hint(Command::NextPane, "More"));
            let file = hint(Command::OpenInFile, "In its file");
            // A place for them also where a row has none, so that nothing moves.
            div().min_h(rems(1.3)).across(0.9).children(keys).children(more).child(file)
        });
        let card = Dialog::new(open.title.clone(), if own.is_some() { 36. } else { 32. });
        let card = match own {
            Some(own) => card.footer(own),
            None => card,
        };
        card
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
    pub(super) fn confirm_card(&self, question: &Question, cx: &mut Context<Self>) -> AnyElement {
        let flows = &question.flows[..];
        let label = flows[0].job().action.label.clone();
        let (width, note, yes) = match flows {
            [flow] => (30., flow.job().name(), label.clone()),
            _ => (34., format!("{} items", flows.len()), format!("{label}: all {}", flows.len())),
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
                    .children(told(flows)),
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
            (
                first.flow.job().name(),
                lines.children(said.iter().map(|line| div().child(line.clone()))),
            )
        };
        let here = (self.stop == 1).then_some(Command::MenuPick);
        let stop = Button::new("stop", "Stop", Kind::Plain)
            .pressed_by(here)
            .on_click(cx.listener(|this, _, window, cx| this.stop_shown(window, cx)));
        let body = div().p(rems(0.9)).flex().gap(rems(0.6)).child(spinner("progress", cx));
        let card = Dialog::new(first.flow.job().action.label.clone(), 34.)
            .note(note)
            .child(body.child(says))
            .footer(div().flex_1())
            .footer(ring(stop, self.stop == 1, ui))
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
        let card =
            problem_card(&failure.problem, failure.item.as_ref(), again, Some(self.stop), ui);
        Dialog::new("That did not work", 38.).child(body.child(card)).into_any_element()
    }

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

    /// Every theme in its own colors and shapes. The page behind shows the
    /// selected one.
    pub(super) fn themes_card(&self, id: &str, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let themes = self.host.themes();
        let selected = themes.get(id);
        let tiles = themes.all().iter().enumerate().map(|(index, theme)| {
            let id = theme.id.clone();
            theme_tile(theme, theme.id == selected.id, true, ui).id(("theme", index)).on_click(
                cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.use_theme(&id, window, cx);
                }),
            )
        });
        let tiles = div().id("themes").overflow_y_scroll().p(rems(0.6)).children(tiles);
        let id = selected.id.clone();
        Dialog::new("Themes", 62.)
            .note(selected.about.clone())
            .child(tiles.flex().flex_wrap().gap(rems(0.2)))
            .footer(ring(self.modes(ui, cx), self.stop == 1, ui))
            .footer(div().flex_1())
            .footer(leave("Keep the old one"))
            .footer(
                Button::of(Command::MenuPick, Kind::Primary).label("Use it").icon(None).on_click(
                    cx.listener(move |this, _, window, cx| this.use_theme(&id, window, cx)),
                ),
            )
            .into_any_element()
    }

    /// Light or dark, for the dialog of the themes.
    fn modes(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let all = setting::MODE.choices(&self.config);
        let on = all.iter().position(|choice| choice.row.on).unwrap_or(0);
        let labels = all.iter().map(|choice| choice.row.label.clone()).collect::<Vec<_>>();
        let this = cx.weak_entity();
        segments(100, &labels, Some(on), None, ui, move |at, window, cx| {
            let pick = all[at].pick.clone();
            let _ = this.update(cx, |this, cx| this.pick(pick, window, cx));
        })
    }

    /// Every key with what it does, by the place where it works.
    pub fn listed_keys(&self, cx: &App) -> Vec<(&'static str, Vec<KeyLine>)> {
        let brings = self.host.brings();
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
                        "Go to a preview by its number".to_string()
                    }
                    Bound::Command(command) if Command::TABS.contains(command) => continue,
                    Bound::Command(command) => command.title().to_string(),
                    Bound::Off => continue,
                    Bound::Action(action) => match action.find(&self.actions) {
                        Some(here) => here.label.clone(),
                        None => recorder::name_of(&self.host, &brings, bound),
                    },
                };
                match lines.iter_mut().find(|(have, _)| *have == name) {
                    Some((_, chords)) => chords.push(chord.clone()),
                    None => lines.push((name, vec![chord.clone()])),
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
            .footer(Button::of(Command::MenuUp, Kind::Hint).within(IN_SETTINGS).label(""))
            .footer(Button::of(Command::MenuDown, Kind::Hint).within(IN_SETTINGS).label("Scroll"))
            .footer(div().flex_1())
            .footer(
                Button::new("change-keys", "Change them in the settings", Kind::Hint)
                    .on_click(|_, window, cx| Ui::run(&Command::Settings.into(), window, cx)),
            )
            .into_any_element()
    }
}
