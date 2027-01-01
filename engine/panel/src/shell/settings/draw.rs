//! Draw the page: the sections, the rows, and the keys that work now.

use super::{
    controls::{button, does},
    keymap::Recording,
    parts::{Act, Control, Part, Row},
    Edit, Page, Section,
};
use crate::{
    components::{
        close, glyph, icon, input, into_sight, mark, problem_card, row as list_row, spinner, tip,
        Button, Kind,
    },
    shell::form::recorder::{Ask, IN_FORMS, IN_SETTINGS},
    theme::{Shapes, MONO},
    ui::Ui,
};
use gpui::{
    div, prelude::*, px, rems, AnyElement, App, Context, CursorStyle, Div, SharedString, Stateful,
    Window,
};
use gpui_component::{h_flex, v_flex};
use navgator_core::command::{Command, Where};
use std::rc::Rc;

/// Below this width in rems the sections are icons.
const NARROW: f32 = 40.;
/// Below this height in rems nothing but the rows has room.
const LOW: f32 = 34.;

/// Some keys of the list work here too, after those of the page.
const WITH_THE_LIST: &[Where] = &[Where::Settings, Where::Menu, Where::Always, Where::List];

/// A title that folds what is below it, with the signs of the list.
fn heading(row: &Row, open: bool, bad: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    let sign = div()
        .flex_none()
        .w(rems(0.75))
        .flex()
        .justify_center()
        .code()
        .text_size(rems(ui.size.icon * 0.85))
        .text_color(palette.muted)
        .child(if open { "\u{f0d7}" } else { "\u{f0da}" });
    let title = div()
        .flex_none()
        .font_weight(palette.strong())
        .text_color(palette.accent)
        .child(row.label.clone());
    h_flex()
        .min_h(rems(ui.size.row))
        .gap(rems(ui.size.gap + 0.1))
        .child(sign)
        .child(title)
        .child(div().quiet(ui).rest().truncate().child(row.about.clone()))
        .children(bad.then(|| glyph("\u{f071}", ui).text_color(palette.error_ink)))
        .child(div().quiet(ui).flex_none().child(row.value.clone()))
}

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let narrow = window.viewport_size().width < px(ui.rem * NARROW * 1.2);
        let low = window.viewport_size().height < px(ui.rem * LOW);
        if std::mem::replace(&mut self.low, low) != low {
            if let Some(editor) = &self.editor {
                editor.update(cx, |editor, _| editor.fields.brief = !low);
            }
        }
        let parts = (0..self.parts.len()).map(|at| self.part(at, &ui, cx)).collect::<Vec<_>>();
        let rows = v_flex()
            .id("setting-rows")
            .rest()
            .h_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(rems(ui.size.pane))
            .pt(rems(ui.size.pane * 0.6))
            .pb(rems(1.5))
            .children(parts);
        let sections = self.sections(narrow, &ui, cx);
        v_flex()
            .id("settings")
            .track_focus(&self.root)
            .size_full()
            .on_click(|_, _, cx| cx.stop_propagation())
            // A click beside a field must not leave the keys nowhere.
            .on_any_mouse_down(cx.listener(|_, _, window, cx| {
                cx.defer_in(window, |this, window, cx| {
                    if this.root.is_focused(window) {
                        this.focus(window, cx);
                    }
                });
            }))
            .child(self.header(&ui))
            .child(div().flex_1().min_h_0().flex().child(sections).child(rows))
            .children((!low).then(|| self.how_it_works(&ui, cx)))
            .child(self.footer(&ui, cx))
            .text_color(ui.palette.ink)
    }
}

impl Page {
    fn header(&self, ui: &Ui) -> Div {
        let palette = ui.palette;
        let has_keys = self.editor.is_none() && self.recording.is_none();
        let search = h_flex()
            .rest()
            .h(rems(1.75))
            .px(rems(0.5))
            .gap(rems(0.35))
            .bg(palette.surface)
            .text_color(palette.ink)
            .outlined(&palette)
            .when(has_keys, |field| field.border_color(palette.accent))
            .child(glyph("\u{f002}", ui).text_color(palette.muted))
            .child(div().rest().child(input(&self.search)));
        h_flex()
            .flex_none()
            .h(rems(ui.size.header))
            .pl(rems(ui.size.pane + 0.2))
            .pr(rems(0.4))
            .gap(rems(0.9))
            .bg(palette.bar)
            .text_color(palette.bar_ink)
            .border_b_1()
            .border_color(palette.hairline)
            .child(div().flex_none().font_weight(palette.strong()).child("Settings"))
            .child(search)
            .child(close())
    }

    fn sections(&self, narrow: bool, ui: &Ui, cx: &mut Context<Self>) -> Stateful<Div> {
        let palette = ui.palette;
        let rows = Section::ALL.map(|section| {
            let on = section == self.section && !self.searches();
            let bad = match section {
                Section::Look => !self.host.themes().broken.is_empty(),
                Section::Sources => {
                    self.host.catalog().sources.iter().any(|one| one.problem.is_some())
                }
                Section::Plugins => self.host.plugins().any(|info| info.problem.is_some()),
                _ => false,
            };
            let color = match on {
                _ if bad && narrow => palette.error_ink,
                true => palette.accent,
                false => palette.muted,
            };
            let row = list_row(("section", section as usize), on, false, ui)
                .rounded(palette.corner())
                .when(on, |row| row.font_weight(palette.strong()))
                .child(glyph(section.icon(), ui).text_color(color));
            let row = match narrow {
                true => row.tooltip(tip(section.title(), None)),
                false => row
                    .child(div().flex_1().child(section.title()))
                    .children(bad.then(|| glyph("\u{f071}", ui).text_color(palette.error_ink))),
            };
            row.on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open(section, window, cx);
                this.focus(window, cx);
            }))
        });
        v_flex()
            .id("setting-sections")
            .overflow_y_scroll()
            .track_scroll(&self.sidebar)
            .flex_none()
            .w(rems(if narrow { 3.6 } else { 9.6 }))
            .h_full()
            .px(rems(0.4))
            .py(rems(ui.size.pane * 0.8))
            .gap(rems(0.08))
            .border_r_1()
            .border_color(palette.hairline)
            .children(rows)
    }

    /// The mechanism behind the row or the field with the keyboard, or under the
    /// mouse. It has a place of its own, so that nothing moves when it changes.
    /// What needs more lines grows over the rows.
    fn how_it_works(&self, ui: &Ui, cx: &App) -> Div {
        const LINES: f32 = 2.;
        let palette = ui.palette;
        let line = ui.size.small * 1.4;
        let text = self.how(cx).map(|how| {
            let sign = glyph("\u{f05a}", ui).flex_none().text_color(palette.accent);
            div().flex().items_start().gap(rems(0.5)).child(sign).child(div().rest().child(how))
        });
        div().relative().flex_none().h(rems(line * LINES + 0.6)).child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .min_h_full()
                .px(rems(ui.size.pane + 0.1))
                .py(rems(0.25))
                .border_t_1()
                .border_color(palette.hairline)
                .bg(palette.surface)
                .quiet(ui)
                .line_height(rems(line))
                .children(text),
        )
    }

    /// How what the user looks at works, without what its row says already.
    pub fn how(&self, cx: &App) -> Option<SharedString> {
        let row = |at: usize| {
            let row = self.parts.get(at)?.row()?;
            Some(row.says().1).filter(|how| !how.is_empty()).map(SharedString::from)
        };
        let editor = self.editor.as_ref().map(|editor| &editor.read(cx).fields);
        // The form has the keyboard, and it lies in a row that the mouse is on.
        let over = self.over.filter(|at| editor.is_none() || *at != self.at);
        over.and_then(row).or_else(|| editor?.how()).or_else(|| row(self.at))
    }

    // --------------------------------------------------------------- parts

    fn part(&self, at: usize, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        let side = rems(ui.size.side + 0.1);
        match &self.parts[at] {
            Part::Title(title, note) => h_flex()
                .flex_none()
                .px(side)
                .pt(rems(if at == 0 { 0.2 } else { 0.95 }))
                .pb(rems(0.25))
                .flex_wrap()
                .gap_x(rems(0.6))
                .child(
                    div()
                        .font_weight(palette.strong())
                        .text_color(palette.accent)
                        .child(title.clone()),
                )
                // Below the title when it does not fit beside it.
                .child(div().quiet(ui).max_w_full().child(note.clone()))
                .into_any_element(),
            Part::Note(text) => div()
                .flex_none()
                .px(side)
                .py(rems(0.4))
                .text_color(palette.muted)
                .child(text.clone())
                .into_any_element(),
            Part::Row(row) => self.row_part(at, row, ui, cx),
        }
    }

    /// The icon, the texts and the control.
    fn line(&self, at: usize, row: &Row, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let palette = ui.palette;
        if let Control::Fold { open, bad } = row.control {
            return heading(row, open, bad, ui);
        }
        let muted = palette.muted;
        let label = div()
            .truncate()
            .when(row.code, |label| label.font_family(MONO).text_size(rems(ui.size.text * 0.92)))
            .when(row.off, |label| label.text_color(muted))
            .child(row.label.clone());
        let about = if self.low { row.about.clone() } else { row.says().0.into() };
        let about = div().quiet(ui).line_height(rems(ui.size.small * 1.4)).child(about);
        let has_about = !row.about.is_empty();
        let value = div().quiet(ui).flex_none().child(row.value.clone());
        h_flex()
            .min_h(rems(ui.size.row))
            .gap(rems(ui.size.gap + 0.1))
            .children(row.icon.as_ref().map(|own| {
                let color = if row.off { muted.opacity(0.6) } else { muted };
                icon(own, &row.label, ui).text_color(color)
            }))
            .child(v_flex().rest().child(label).children(has_about.then_some(about)))
            .children((!row.value.is_empty()).then_some(value))
            .children(row.loading.then(|| spinner(format!("row-{at}"), cx)))
            .children(self.control(at, row, ui, cx))
    }

    fn row_part(&self, at: usize, row: &Row, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        let on = at == self.at;
        let themes = matches!(row.control, Control::Themes);
        let folds = matches!(row.control, Control::Fold { .. });
        // While the keyboard is among them, all of them show.
        let picked = self.picked.as_ref().filter(|_| on);
        let more = row.more.iter().enumerate().filter(|_| picked.is_none() && (on || row.always));
        let more = more.map(|(index, (label, act))| {
            button(&format!("more-{index}"), label.clone(), at, act, cx)
        });
        let mut more = more.collect::<Vec<_>>();
        more.extend(row.reset.as_ref().filter(|_| on && picked.is_none()).map(|act| {
            Button::of(Command::Reset, Kind::Plain)
                .within(self.places())
                .label("Built-in keys")
                .on_click(does(at, act, cx))
        }));
        if on && picked.is_none() && self.editor.is_none() && !row.more.is_empty() {
            more.push(
                Button::of(Command::Actions, Kind::Hint)
                    .within(self.places())
                    .label("Choose")
                    .on_click(cx.listener(|this, _, _, cx| this.show_offers(cx))),
            );
        }
        if let Some(picked) = picked {
            more.extend(self.offers().iter().enumerate().map(|(index, (label, act))| {
                match label == picked {
                    true => Button::of(Command::MenuPick, Kind::Primary)
                        .within(self.places())
                        .icon(None)
                        .label(label.clone())
                        .on_click(does(at, act, cx)),
                    false => button(&format!("offer-{index}"), label.clone(), at, act, cx),
                }
            }));
        }
        let failed = self.problem.as_ref().filter(|(key, _)| *key == row.key);
        let problems = row.problem.iter().chain(failed.map(|(_, problem)| problem));
        let problems = problems.map(|problem| {
            let again = |window: &mut Window, cx: &mut App| {
                Ui::run(&Command::Refresh.into(), window, cx);
            };
            let card = problem_card(problem, None, Some(Box::new(again)), None, ui);
            div().pt(rems(0.25)).pb(rems(0.3)).child(card)
        });
        let editor = self.editor.clone().filter(|_| self.edited.key == row.key);
        let mark = mark(palette.mark.max(2.), palette.accent);
        let enter = row.enter.clone();
        div()
            .id(("part", at))
            .relative()
            .flex_none()
            .pr(rems(ui.size.side + 0.1))
            // The mark of the selection is wide in some themes.
            .pl(rems(ui.size.side + 0.1) + rems(palette.mark / ui.rem * 0.5))
            .py(rems(ui.size.row * 0.09))
            .when(folds && at > 0, |part| part.mt(rems(0.35)))
            .rounded(palette.corner())
            .map(|part| match on {
                true => part.bg(palette.raised).child(mark),
                false => part.hover(move |style| style.bg(palette.raised.opacity(0.5))),
            })
            .when(enter.is_some(), |part| part.cursor(CursorStyle::PointingHand))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                if *on || this.over == Some(at) {
                    this.over = on.then_some(at);
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                match &enter {
                    // A click into the open form is no click on its row.
                    Some(act) if this.editor.is_none() || this.at != at => {
                        this.press(at, act, window, cx);
                    }
                    _ => {
                        this.at = at;
                        cx.notify();
                    }
                }
            }))
            .children(
                editor
                    .is_some()
                    .then(|| into_sight(Rc::clone(&self.bring), self.scroll.clone(), 1.75)),
            )
            .child(self.line(at, row, ui, cx))
            .children(themes.then(|| self.theme_tiles(at, ui, cx)))
            .when(!more.is_empty(), |part| {
                let more = div().wrap(0.4).children(more);
                part.child(more.pt(rems(0.3)).pb(rems(0.3)))
            })
            .children(problems)
            .children(on.then(|| self.taken(ui, cx)).flatten())
            .children(editor.map(|editor| {
                div()
                    .cursor(CursorStyle::Arrow)
                    .mt(rems(0.35))
                    .mb(rems(0.35))
                    .p(rems(0.75))
                    .bg(palette.surface)
                    .outlined(&palette)
                    .child(editor)
            }))
            .into_any_element()
    }

    /// The mouse did something with a row.
    pub(super) fn press(
        &mut self,
        at: usize,
        act: &Act,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        self.at = at;
        self.picked = None;
        self.stop_recording(cx);
        act(self, window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    // -------------------------------------------------------------- footer

    /// Where a key counts now. In a form, some belong to the text.
    fn places(&self) -> &'static [Where] {
        if self.editor.is_some() {
            IN_FORMS
        } else {
            IN_SETTINGS
        }
    }

    /// The keys that do something with the selected row.
    pub fn hinted(&self, cx: &App) -> Vec<(Command, SharedString)> {
        match &self.recording {
            Some(Recording::Taken { .. }) => return Vec::new(),
            Some(_) => return vec![(Command::Back, "Stop".into())],
            None => {}
        }
        if let Some(editor) = &self.editor {
            let all = hinted_in(editor.read(cx), cx).into_iter();
            // While a key is recorded, this one would be it.
            let in_file = editor.read(cx).fields.asks.is_none() && self.spot(cx).is_some();
            let in_file = in_file.then_some((Command::OpenInFile, "In its file"));
            return all.chain(in_file).map(|(command, label)| (command, label.into())).collect();
        }
        if self.picked.is_some() {
            return vec![
                (Command::MenuPick, "Do it".into()),
                (Command::Less, "".into()),
                (Command::More, "Another one".into()),
                (Command::Back, "Back".into()),
            ];
        }
        let mut hints = Vec::<(Command, SharedString)>::new();
        if let Some(row) = self.row() {
            hints.extend(
                match &row.control {
                    Control::Switch { .. } if row.enter.is_none() => Some("Turn"),
                    Control::Fold { open: true, .. } => Some("Fold"),
                    Control::Fold { .. } => Some("Unfold"),
                    Control::Keys(_) if row.entry.is_none() => Some("New key"),
                    Control::Button(label) => Some(label.trim_end_matches('…')),
                    _ if row.enter.is_some() => Some("Edit"),
                    _ => None,
                }
                .map(|label| (Command::MenuPick, label.to_string().into())),
            );
            if matches!(
                row.control,
                Control::Choice { .. } | Control::Step { .. } | Control::Themes
            ) {
                hints.extend([(Command::Less, "".into()), (Command::More, "Change".into())]);
            }
            if let Control::Fold { open, .. } = row.control {
                hints.push(match open {
                    true => (Command::FoldAll, "Fold all".into()),
                    false => (Command::UnfoldAll, "Unfold all".into()),
                });
            }
            // In a search the key belongs to the text.
            let removes = row.remove.is_some() && !self.searches();
            hints.extend(removes.then_some((Command::Remove, "Remove".into())));
            hints.extend(row.reset.is_some().then_some((Command::Reset, "Built-in keys".into())));
            hints.extend(row.entry.is_some().then_some((Command::MoveUp, "Move".into())));
            let in_file = self.spot(cx).is_some();
            hints.extend(in_file.then_some((Command::OpenInFile, "In its file".into())));
            hints.extend((!self.offers().is_empty()).then_some((Command::Actions, "More".into())));
        }
        hints.extend(self.pressed.is_some().then_some((Command::Back, "All keys".into())));
        let back = self.came_from.is_some();
        hints.extend(back.then_some((Command::Back, "Back to the plugin".into())));
        hints.push((Command::NextTab, "Next section".into()));
        hints
    }

    fn footer(&self, ui: &Ui, cx: &Context<Self>) -> Div {
        let palette = ui.palette;
        let places = self.places();
        let hints = self.hinted(cx).into_iter().map(|(command, label)| {
            let places = match command {
                Command::Less | Command::More | Command::Press => IN_SETTINGS,
                // Also in a form, which takes no other key of a menu.
                Command::OpenInFile => IN_SETTINGS,
                _ if command.place() == Where::List => WITH_THE_LIST,
                _ => places,
            };
            Button::of(command, Kind::Hint).within(places).label(label)
        });
        let last = self.host.last_change().map(|last| {
            let undo = Button::of(Command::Undo, Kind::Plain).within(places);
            h_flex()
                .max_w(rems(20.))
                .min_w_0()
                .gap(rems(0.5))
                .child(div().min_w_0().truncate().text_color(palette.muted).child(last))
                .child(undo.icon(None).label("Undo"))
        });
        h_flex()
            .flex_none()
            .h(rems(ui.size.footer + 0.5))
            .px(rems(ui.size.pane + 0.1))
            .gap(rems(0.8))
            .border_t_1()
            .border_color(palette.hairline)
            .text_size(rems(ui.size.small))
            .child(
                h_flex()
                    .rest()
                    // One line. What has no room goes away as a whole.
                    .h(rems(1.35))
                    .overflow_hidden()
                    .flex_wrap()
                    .gap_x(rems(0.9))
                    .gap_y(rems(0.5))
                    .children(hints),
            )
            .children(last)
            .child(Button::of(Command::OpenConfig, Kind::Plain).icon(None).label("Config file"))
    }
}

/// The keys that do something in the open form.
fn hinted_in(editor: &super::Editor, cx: &App) -> Vec<(Command, &'static str)> {
    let fields = &editor.fields;
    if fields.all.is_empty() {
        return vec![(Command::Back, "Done")];
    }
    let at_once = matches!(editor.edit, Edit::Plugin(_));
    let done = match fields.enters() {
        _ if editor.edit == Edit::Lookup => "Do this",
        Some(other) => other,
        None if at_once => "Done",
        None => "Save",
    };
    match &fields.asks {
        Some(Ask::Press | Ask::Escape) => vec![(Command::Back, "Stop")],
        Some(Ask::Taken(_)) => Vec::new(),
        None if fields.suggestions.picked.is_some() => {
            vec![(Command::Confirm, done), (Command::Back, "Back to the text")]
        }
        None => {
            let mut all = fields.hints();
            all.extend([(Command::Confirm, done), (Command::Accept, "Next field")]);
            all.extend(editor.can_discard(cx).then_some((Command::Discard, "Discard")));
            all.extend((!at_once).then_some((Command::Back, "Close")));
            all
        }
    }
}
