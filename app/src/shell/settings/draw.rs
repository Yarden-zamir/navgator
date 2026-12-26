//! Draw the page: the sections, the rows, and the keys that work now.

use super::{
    form,
    keymap::{place, Recording},
    parts::{Act, Control, Part, Row},
    Page, Section,
};
use crate::{
    components::{
        glyph, icon, input, keycap, problem_card, row as list_row, spinner, tip, Button, Kind,
    },
    shell::cards::{sample, segments},
    theme::{Palette, Shapes, MONO},
    ui::Ui,
};
use gpui::{
    div, prelude::*, px, rems, AnyElement, Context, CursorStyle, Div, SharedString, Window,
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
            .child(self.footer(&ui))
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

    fn sections(&self, narrow: bool, ui: &Ui, cx: &mut Context<Self>) -> Div {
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
            .flex_none()
            .w(rems(if narrow { 3.6 } else { 9.6 }))
            .h_full()
            .px(rems(0.4))
            .pt(rems(ui.size.pane * 0.8))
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
                .items_center()
                .gap(rems(0.6))
                .child(
                    div()
                        .font_weight(palette.strong())
                        .text_color(palette.accent)
                        .child(title.clone()),
                )
                .child(
                    div()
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
        let editor = self.editor.as_ref().filter(|one| one.key == row.key);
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
                div()
                    .pt(rems(0.25))
                    .pb(rems(0.3))
                    .child(problem_card(problem, Some(again), ui))
            }))
            .children(self.taken(recording, ui, cx))
            .children(editor.map(|editor| form::draw(self, editor, ui, cx)))
            .into_any_element()
    }

    /// The mouse did something with a row.
    fn press(&mut self, at: usize, act: &Act, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        self.at = at;
        self.stop_recording();
        act(self, window, cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn control(
        &self,
        at: usize,
        row: &Row,
        recording: Option<&Recording>,
        ui: &Ui,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let palette = ui.palette;
        let this = cx.weak_entity();
        Some(match &row.control {
            Control::None | Control::Themes => return None,
            Control::Choice { all, on } => {
                let (all, on) = (all.clone(), *on);
                let values = all.iter().enumerate();
                let values = values
                    .map(|(index, (label, _))| (index.to_string(), label.to_string()))
                    .collect::<Vec<_>>();
                let turn = move |by: isize, window: &mut Window, cx: &mut gpui::App| {
                    let act = all[(on as isize + by) as usize].1.clone();
                    let _ = this.update(cx, |this, cx| this.press(at, &act, window, cx));
                };
                div()
                    .flex_none()
                    .child(segments(300 + at, &values, &on.to_string(), ui, turn))
                    .into_any_element()
            }
            Control::Switch { on, turn } => {
                let turn = turn.clone();
                switch(*on, ui)
                    .id(("switch", at))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.press(at, &turn, window, cx);
                    }))
                    .into_any_element()
            }
            Control::Step { text, less, more } => {
                let button = |id: &'static str, sign: &'static str, act: &Act| {
                    let act = act.clone();
                    Button::new(format!("{id}-{at}"), sign, Kind::Plain).on_click(cx.listener(
                        move |this, _, window, cx| {
                            this.press(at, &act, window, cx);
                        },
                    ))
                };
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.3))
                    .child(button("less", "−", less))
                    .child(
                        div()
                            .w(rems(2.2))
                            .flex()
                            .justify_center()
                            .child(text.clone()),
                    )
                    .child(button("more", "+", more))
                    .into_any_element()
            }
            Control::Button(label) => {
                let act = row.enter.clone();
                Button::new(format!("button-{at}"), label.clone(), Kind::Plain)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(act) = &act {
                            this.press(at, act, window, cx);
                        }
                    }))
                    .into_any_element()
            }
            Control::Keys(keys) => {
                let waits = recording.filter(|one| !matches!(one, Recording::Taken { .. }));
                if waits.is_some() {
                    return Some(waiting(ui).into_any_element());
                }
                let caps = keys.iter().enumerate().map(|(index, key)| {
                    let remove = key.remove.clone().filter(|_| at == self.at);
                    div()
                        .flex()
                        .items_center()
                        .child(keycap(&key.chord, false, ui))
                        .children(remove.map(|act| {
                            div()
                                .id(SharedString::from(format!("unbind-{at}-{index}")))
                                .px(rems(0.2))
                                .text_color(palette.muted)
                                .cursor(CursorStyle::PointingHand)
                                .hover(move |style| style.text_color(palette.error_ink))
                                .child("×")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.press(at, &act, window, cx);
                                }))
                        }))
                });
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.3))
                    .children(caps.collect::<Vec<_>>())
                    .into_any_element()
            }
        })
    }

    /// Small drawings of all themes. The page shows the chosen one.
    fn theme_tiles(&self, at: usize, ui: &Ui, cx: &mut Context<Self>) -> Div {
        let palette = ui.palette;
        let now = self.theme_at();
        let tiles = self.themes.all.iter().enumerate().map(|(index, theme)| {
            let on = index == now;
            div()
                .id(("theme-tile", index))
                .w(rems(8.3))
                .p(rems(0.14))
                .flex()
                .flex_col()
                .gap(rems(0.25))
                .border_2()
                .border_color(if on {
                    palette.accent
                } else {
                    gpui::transparent_black()
                })
                .rounded(palette.card_corner())
                .cursor(CursorStyle::PointingHand)
                .child(sample(&Palette::new(theme, palette.dark), ui))
                .child(
                    div()
                        .truncate()
                        .text_size(rems(ui.size.small + 0.04))
                        .when(on, |name| name.font_weight(palette.strong()))
                        .child(theme.name.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.at = at;
                    this.use_theme(index, cx);
                    this.focus(window, cx);
                }))
        });
        div()
            .pt(rems(0.3))
            .flex()
            .flex_wrap()
            .gap(rems(0.25))
            .children(tiles)
    }

    /// The key that the user pressed belongs to something else.
    fn taken(&self, recording: Option<&Recording>, ui: &Ui, cx: &mut Context<Self>) -> Option<Div> {
        let Some(Recording::Taken { chord, wanted, by }) = recording else {
            return None;
        };
        let palette = ui.palette;
        let others = by.iter().map(|(at, bound)| {
            div()
                .flex()
                .items_center()
                .gap(rems(0.4))
                .child(keycap(chord, true, ui))
                .child(format!("does “{}” now", self.name_of(bound)))
                .child(
                    div()
                        .text_color(palette.muted)
                        .text_size(rems(ui.size.small))
                        .child(place(*at).to_lowercase()),
                )
        });
        Some(
            div()
                .mt(rems(0.3))
                .mb(rems(0.3))
                .p(rems(0.6))
                .flex()
                .flex_col()
                .gap(rems(0.4))
                .bg(palette.surface)
                .outlined(&palette)
                .border_color(palette.accent)
                .children(others.collect::<Vec<_>>())
                .child(
                    div()
                        .flex()
                        .gap(rems(0.4))
                        .child(
                            Button::of(Command::MenuPick, Kind::Primary)
                                .icon(None)
                                .label(format!("Use it for “{}”", self.name_of(wanted)))
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.take_key(window, cx)),
                                ),
                        )
                        .child(
                            Button::of(Command::Back, Kind::Plain)
                                .icon(None)
                                .label("Leave it")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.recording = None;
                                    this.focus(window, cx);
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    // -------------------------------------------------------------- footer

    /// The keys that do something with the selected row.
    fn hints(&self) -> Vec<Button> {
        let hint =
            |command: Command, label: &'static str| Button::of(command, Kind::Hint).label(label);
        if let Some(recording) = &self.recording {
            return match recording {
                Recording::Taken { .. } => Vec::new(),
                _ => vec![hint(Command::Back, "Stop")],
            };
        }
        if let Some(editor) = &self.editor {
            let done = if editor.edit == super::editor::Edit::Lookup {
                "Always show it"
            } else {
                "Save"
            };
            return vec![
                hint(Command::Confirm, done),
                hint(Command::Accept, "Next field"),
                hint(Command::Back, "Cancel"),
            ];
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
            hints.extend(label.map(|label| hint(Command::MenuPick, label)));
            let turns = matches!(
                row.control,
                Control::Choice { .. } | Control::Step { .. } | Control::Themes
            );
            if turns {
                hints.push(hint(Command::Less, ""));
                hints.push(hint(Command::More, "Change"));
            }
            if row.remove.is_some() {
                hints.push(hint(Command::Remove, "Remove"));
            }
            if row.shift.is_some() {
                hints.push(hint(Command::MoveUp, "Move"));
            }
        }
        hints.push(hint(Command::NextPane, "Next section"));
        hints
    }

    fn footer(&self, ui: &Ui) -> Div {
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
                    .children(self.hints()),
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
                            .icon(None)
                            .label("Undo"),
                    )
            }))
            .child(Button::of(Command::OpenConfig, Kind::Plain).label("Config file"))
    }
}

fn waiting(ui: &Ui) -> Div {
    let palette = ui.palette;
    div()
        .flex_none()
        .px(rems(0.5))
        .py(rems(0.1))
        .rounded(palette.corner())
        .bg(palette.accent)
        .text_color(palette.accent_ink)
        .text_size(rems(ui.size.small + 0.04))
        .child("Press the keys")
}

/// On or off, readable without colors: the knob moves and the track fills.
pub(super) fn switch(on: bool, ui: &Ui) -> Div {
    let palette = ui.palette;
    let round = |size: f32| {
        if palette.mono {
            px(0.)
        } else {
            px(size * ui.rem)
        }
    };
    div()
        .flex_none()
        .w(rems(2.1))
        .h(rems(1.15))
        .p(rems(0.13))
        .flex()
        .items_center()
        .when(on, |track| track.justify_end())
        .rounded(round(0.6))
        .border(palette.edge())
        .border_color(if on && !palette.cards {
            palette.accent
        } else {
            palette.line
        })
        .bg(if on { palette.accent } else { palette.surface })
        .cursor(CursorStyle::PointingHand)
        .child(div().size(rems(0.68)).rounded(round(0.4)).bg(if on {
            palette.accent_ink
        } else {
            palette.muted
        }))
}
