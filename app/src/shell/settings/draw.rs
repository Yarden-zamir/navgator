//! Draw the page: the sections, the rows, and the keys that work now.

use super::{
    keymap::Recording,
    parts::{Act, Control, Part, Row},
    Page, Section,
};
use crate::{
    components::{glyph, icon, input, problem_card, row as list_row, spinner, tip, Button, Kind},
    shell::form::recorder::{Ask, IN_FORMS, IN_SETTINGS},
    theme::{Shapes, MONO},
    ui::Ui,
};
use gpui::{
    div, prelude::*, px, rems, AnyElement, App, Context, CursorStyle, Div, Stateful, Window,
};
use navgator_core::command::Command;

/// Below this width in rems the sections are icons.
const NARROW: f32 = 40.;

impl Render for Page {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let palette = ui.palette;
        let narrow = window.viewport_size().width < px(ui.rem * NARROW * 1.2);
        let parts = (0..self.parts.len())
            .map(|at| self.part(at, &ui, cx))
            .collect::<Vec<_>>();
        div()
            .id("settings")
            .track_focus(&self.root)
            .size_full()
            .flex()
            .flex_col()
            .on_click(|_, _, cx| cx.stop_propagation())
            // A click beside a field must not leave the keys nowhere.
            .on_any_mouse_down(cx.listener(|_, _, window, cx| {
                cx.defer_in(window, |this, window, cx| {
                    if this.root.is_focused(window) {
                        this.focus(window, cx);
                    }
                });
            }))
            .child(self.header(&ui, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.sections(narrow, &ui, cx))
                    .child(
                        div()
                            .id("setting-rows")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .px(rems(ui.size.pane))
                            .pt(rems(ui.size.pane * 0.6))
                            .pb(rems(1.5))
                            .flex()
                            .flex_col()
                            .children(parts),
                    ),
            )
            .child(self.footer(&ui, cx))
            .text_color(palette.ink)
    }
}

impl Page {
    fn header(&self, ui: &Ui, _: &mut Context<Self>) -> Div {
        let palette = ui.palette;
        div()
            .flex_none()
            .h(rems(ui.size.header))
            .pl(rems(ui.size.pane + 0.2))
            .pr(rems(0.4))
            .flex()
            .items_center()
            .gap(rems(0.9))
            .bg(palette.bar)
            .text_color(palette.bar_ink)
            .border_b_1()
            .border_color(palette.hairline)
            .child(
                div()
                    .flex_none()
                    .font_weight(palette.strong())
                    .child("Settings"),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(rems(1.75))
                    .px(rems(0.5))
                    .flex()
                    .items_center()
                    .gap(rems(0.35))
                    .bg(palette.surface)
                    .text_color(palette.ink)
                    .outlined(&palette)
                    .when(self.editor.is_none() && self.recording.is_none(), |field| {
                        field.border_color(palette.accent)
                    })
                    .child(glyph("\u{f002}", ui).text_color(palette.muted))
                    .child(div().flex_1().min_w_0().child(input(&self.search))),
            )
            .child(
                Button::of(Command::Back, Kind::Tool)
                    .icon(super::parts::sign("\u{f00d}"))
                    .title("Close"),
            )
    }

    fn sections(&self, narrow: bool, ui: &Ui, cx: &mut Context<Self>) -> Stateful<Div> {
        let palette = ui.palette;
        let catalog = self.host.catalog();
        let trouble = |section: Section| match section {
            Section::Look => !self.themes.broken.is_empty(),
            Section::Sources => catalog.sources.iter().any(|one| one.problem.is_some()),
            Section::Plugins => self.host.plugins().any(|info| info.problem.is_some()),
            _ => false,
        };
        let rows = Section::ALL.into_iter().enumerate().map(|(at, section)| {
            let on = section == self.section && !self.searches();
            let bad = trouble(section);
            list_row(("section", at), on, false, ui)
                .rounded(palette.corner())
                .when(on, |row| row.font_weight(palette.strong()))
                .child(glyph(section.icon(), ui).text_color(if bad && narrow {
                    palette.error_ink
                } else if on {
                    palette.accent
                } else {
                    palette.muted
                }))
                .when(!narrow, |row| {
                    row.child(div().flex_1().child(section.title()))
                })
                .when(narrow, |row| row.tooltip(tip(section.title(), None)))
                .when(bad && !narrow, |row| {
                    row.child(glyph("\u{f071}", ui).text_color(palette.error_ink))
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.open(section, window, cx);
                }))
        });
        div()
            .id("setting-sections")
            .overflow_y_scroll()
            .track_scroll(&self.sidebar)
            .flex_none()
            .w(rems(if narrow { 3.6 } else { 9.6 }))
            .h_full()
            .px(rems(0.4))
            .py(rems(ui.size.pane * 0.8))
            .flex()
            .flex_col()
            .gap(rems(0.08))
            .border_r_1()
            .border_color(palette.hairline)
            .children(rows)
    }

    // --------------------------------------------------------------- parts

    fn part(&self, at: usize, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        match &self.parts[at] {
            Part::Title(title, note) => div()
                .flex_none()
                .px(rems(ui.size.side + 0.1))
                .pt(rems(if at == 0 { 0.2 } else { 0.95 }))
                .pb(rems(0.25))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(rems(0.6))
                .child(
                    div()
                        .font_weight(palette.strong())
                        .text_color(palette.accent)
                        .child(title.clone()),
                )
                .child(
                    div()
                        // Below the title when it does not fit beside it.
                        .max_w_full()
                        .text_size(rems(ui.size.small))
                        .text_color(palette.muted)
                        .child(note.clone()),
                )
                .into_any_element(),
            Part::Note(text) => div()
                .flex_none()
                .px(rems(ui.size.side + 0.1))
                .py(rems(0.4))
                .text_color(palette.muted)
                .child(text.clone())
                .into_any_element(),
            Part::Row(row) => self.row_part(at, row, ui, cx),
        }
    }

    fn row_part(&self, at: usize, row: &Row, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        let on = at == self.at;
        let editor = self.editor.as_ref().filter(|_| self.editor_at == row.key);
        let failed = self.problem.as_ref().filter(|(key, _)| *key == row.key);
        let failed = failed.map(|(_, problem)| problem);
        let recording = self.recording.as_ref().filter(|_| on);
        let themes = matches!(row.control, Control::Themes);
        let enter = row.enter.clone();
        let more = row.more.iter().enumerate().map(|(index, (label, act))| {
            let act = act.clone();
            Button::new(format!("more-{at}-{index}"), label.clone(), Kind::Plain)
                .on_click(cx.listener(move |this, _, window, cx| this.press(at, &act, window, cx)))
        });
        let more = more.collect::<Vec<_>>();
        let line = div()
            .min_h(rems(ui.size.row))
            .flex()
            .items_center()
            .gap(rems(ui.size.gap + 0.1))
            .children(row.icon.as_ref().map(|own| {
                icon(own, &row.label, ui).text_color(if row.off {
                    palette.muted.opacity(0.6)
                } else {
                    palette.muted
                })
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .when(row.code, |label| {
                                label.font_family(MONO).text_size(rems(ui.size.text * 0.92))
                            })
                            .when(row.off, |label| label.text_color(palette.muted))
                            .child(row.label.clone()),
                    )
                    .when(!row.about.is_empty(), |texts| {
                        texts.child(
                            div()
                                .text_size(rems(ui.size.small))
                                .line_height(rems(ui.size.small * 1.4))
                                .text_color(palette.muted)
                                .child(row.about.clone()),
                        )
                    }),
            )
            .when(!row.value.is_empty(), |line| {
                line.child(
                    div()
                        .flex_none()
                        .text_size(rems(ui.size.small))
                        .text_color(palette.muted)
                        .child(row.value.clone()),
                )
            })
            .children(row.loading.then(|| spinner(format!("row-{at}"), cx)))
            .children(self.control(at, row, recording, ui, cx));
        div()
            .id(("part", at))
            .relative()
            .flex_none()
            .pr(rems(ui.size.side + 0.1))
            // The mark of the selection is wide in some themes.
            .pl(rems(ui.size.side + 0.1) + rems(palette.mark / ui.rem * 0.5))
            .py(rems(ui.size.row * 0.09))
            .rounded(palette.corner())
            .when(on, |part| {
                part.bg(palette.raised).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(palette.mark.max(2.)))
                        .bg(palette.accent),
                )
            })
            .when(!on, |part| {
                part.hover(move |style| style.bg(palette.raised.opacity(0.5)))
            })
            .when(enter.is_some(), |part| {
                part.cursor(CursorStyle::PointingHand)
            })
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
            .child(line)
            .when(themes, |part| part.child(self.theme_tiles(at, ui, cx)))
            .when(!more.is_empty() && (on || themes), |part| {
                part.child(
                    div()
                        .pt(rems(0.3))
                        .pb(rems(0.3))
                        .flex()
                        .flex_wrap()
                        .gap(rems(0.4))
                        .children(more),
                )
            })
            .children(row.problem.iter().chain(failed).map(|problem| {
                let again = Box::new(|window: &mut Window, cx: &mut gpui::App| {
                    Ui::run(&Command::Refresh.into(), window, cx);
                });
                div().pt(rems(0.25)).pb(rems(0.3)).child(problem_card(
                    problem,
                    None,
                    Some(again),
                    ui,
                ))
            }))
            .children(self.taken(recording, ui, cx))
            .children(editor.map(|editor| {
                div()
                    .cursor(CursorStyle::Arrow)
                    .mt(rems(0.35))
                    .mb(rems(0.35))
                    .p(rems(0.75))
                    .bg(palette.surface)
                    .outlined(&palette)
                    .child(editor.clone())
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
        self.stop_recording();
        act(self, window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    // -------------------------------------------------------------- footer

    fn hints(&self, cx: &Context<Self>) -> Vec<Button> {
        let places = match &self.editor {
            Some(_) => IN_FORMS,
            None => IN_SETTINGS,
        };
        let hints = self.hinted(cx).into_iter();
        hints
            .map(|(command, label)| Button::of(command, Kind::Hint).within(places).label(label))
            .collect()
    }

    /// The keys that do something with the selected row.
    pub fn hinted(&self, cx: &App) -> Vec<(Command, &'static str)> {
        if let Some(recording) = &self.recording {
            return match recording {
                Recording::Taken { .. } => Vec::new(),
                _ => vec![(Command::Back, "Stop")],
            };
        }
        if let Some(editor) = &self.editor {
            let editor = editor.read(cx);
            let fields = &editor.fields;
            let does = editor.edit == super::editor::Edit::Lookup;
            let done = match fields.enters() {
                _ if does => "Do this",
                Some(other) => other,
                None => "Save",
            };
            return match &fields.asks {
                Some(Ask::Press) => vec![(Command::Back, "Stop")],
                Some(Ask::Taken(_)) => Vec::new(),
                None if fields.suggestions.picked.is_some() => {
                    vec![
                        (Command::Confirm, done),
                        (Command::Back, "Back to the text"),
                    ]
                }
                None => vec![
                    (Command::Confirm, done),
                    (Command::Accept, "Next field"),
                    (Command::Back, "Cancel"),
                ],
            };
        }
        let mut hints = Vec::new();
        if let Some(row) = self.row() {
            let label = match &row.control {
                Control::Switch { .. } if row.enter.is_none() => Some("Turn"),
                Control::Keys(_) if row.key.starts_with("action") => Some("Edit"),
                Control::Keys(_) => Some("New key"),
                Control::Button(_) => Some("Do it"),
                _ if row.enter.is_some() => Some("Edit"),
                _ => None,
            };
            hints.extend(label.map(|label| (Command::MenuPick, label)));
            let turns = matches!(
                row.control,
                Control::Choice { .. } | Control::Step { .. } | Control::Themes
            );
            if turns {
                hints.push((Command::Less, ""));
                hints.push((Command::More, "Change"));
            }
            if row.remove.is_some() {
                hints.push((Command::Remove, "Remove"));
            }
            if row.shift.is_some() {
                hints.push((Command::MoveUp, "Move"));
            }
        }
        hints.push((Command::NextPane, "Next section"));
        hints
    }

    fn footer(&self, ui: &Ui, cx: &Context<Self>) -> Div {
        let palette = ui.palette;
        let last = self.edits.last();
        div()
            .flex_none()
            .h(rems(ui.size.footer + 0.5))
            .px(rems(ui.size.pane + 0.1))
            .flex()
            .items_center()
            .gap(rems(0.8))
            .border_t_1()
            .border_color(palette.hairline)
            .text_size(rems(ui.size.small))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    // One line. What has no room goes away as a whole.
                    .h(rems(1.35))
                    .overflow_hidden()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(rems(0.9))
                    .gap_y(rems(0.5))
                    .children(self.hints(cx)),
            )
            .children(last.map(|last| {
                div()
                    .max_w(rems(20.))
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(rems(0.5))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(palette.muted)
                            .child(last),
                    )
                    .child(
                        Button::of(Command::Undo, Kind::Plain)
                            .within(match &self.editor {
                                // There the key belongs to the text.
                                Some(_) => IN_FORMS,
                                None => IN_SETTINGS,
                            })
                            .icon(None)
                            .label("Undo"),
                    )
            }))
            .child(Button::of(Command::OpenConfig, Kind::Plain).label("Config file"))
    }
}
