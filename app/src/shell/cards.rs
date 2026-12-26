//! The cards that lie above the panes.

use super::{Form, Menu, Shell};
use crate::{
    choice,
    components::{
        field, glyph, icon, keycap, menu, problem_card, row, spinner, Button, Dialog, Field, Kind,
        MenuRow,
    },
    preview,
    theme::{dots, Palette, Shapes, MONO},
    ui::Ui,
};
use gpui::{div, prelude::*, px, rems, AnyElement, App, Context, CursorStyle, Div, Window};
use navgator_core::{
    command::{Bound, Chord, Command, Where},
    plugin::FieldKind,
};
use std::collections::BTreeMap;

/// What some keys do, and the keys.
type KeyLine = (String, Vec<Chord>);

impl Shell {
    pub(super) fn menu_card(&self, open: &Menu, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let rows = open
            .shown
            .iter()
            .map(|&at| open.choices[at].row.clone())
            .collect::<Vec<MenuRow>>();
        let empty = if open.choices.is_empty() {
            "There is nothing to choose here".to_string()
        } else {
            format!("Nothing matches {}", open.text)
        };
        let this = cx.weak_entity();
        let list = menu(
            &rows,
            open.at,
            empty,
            &self.overlay_scroll,
            ui,
            move |at, window, cx| {
                let _ = this.update(cx, |this, cx| this.pick_at(at, window, cx));
            },
        );
        Dialog::new(open.title.clone(), 32.)
            .note(open.note.clone())
            // A short list is faster to read than to search.
            .child(
                div().when(open.choices.len() > 6 || !open.text.is_empty(), |line| {
                    line.flex_none()
                        .px(rems(0.8))
                        .h(rems(2.))
                        .flex()
                        .items_center()
                        .gap(rems(0.4))
                        .border_b_1()
                        .border_color(ui.palette.hairline)
                        .child(glyph("\u{f002}", ui).text_color(ui.palette.muted))
                        .child(if open.text.is_empty() {
                            div().text_color(ui.palette.muted).child("Type to find")
                        } else {
                            div().child(format!("{}▏", open.text))
                        })
                }),
            )
            .child(list)
            .into_any_element()
    }

    pub(super) fn form_card(&self, form: &Form, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        let fields = (0..form.fields.len())
            .filter(|&at| form.shows(at, cx))
            .collect::<Vec<_>>()
            .into_iter()
            .map(|at| self.form_field(form, at, ui, cx))
            .collect::<Vec<_>>();
        let running = form.running.and_then(|id| self.running(id));
        let result = form.outlook.result.clone();
        Dialog::new(form.title.clone(), 38.)
            .note(form.note.clone())
            .child(
                div()
                    .id("fields")
                    .flex_shrink(1.)
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(rems(0.9))
                    .flex()
                    .flex_col()
                    .gap(rems(0.75))
                    .children(fields)
                    .when(!result.is_empty(), |page| {
                        page.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(rems(0.4))
                                .font_family(MONO)
                                .text_size(rems(ui.size.small))
                                .text_color(palette.muted)
                                .child("→")
                                .child(self.host.world().show_path(&result)),
                        )
                    })
                    .children(
                        form.problem
                            .as_ref()
                            .map(|problem| problem_card(problem, form.item.as_ref(), None, ui)),
                    )
                    .children(running.map(|run| {
                        let last = run.messages.last().cloned().unwrap_or_default();
                        div()
                            .flex()
                            .gap(rems(0.5))
                            .child(spinner("form-runs", cx))
                            .child(last)
                    })),
            )
            .footer(div().flex_1())
            .footer(
                Button::of(Command::Back, Kind::Plain)
                    .label("Cancel")
                    .icon(None),
            )
            .footer(
                Button::of(Command::Confirm, Kind::Primary)
                    .label(form.verb.clone())
                    .icon(None)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            )
            .into_any_element()
    }

    fn form_field(&self, form: &Form, at: usize, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let own = &form.fields[at];
        let active = at == form.active;
        let now = own.text(cx);
        let control = match (&own.field.kind, own.control()) {
            (_, Some(input)) => input.into_any_element(),
            (FieldKind::Choice(all), _) => {
                let values = all.iter().map(|one| {
                    let label = if one.label.is_empty() {
                        one.value.clone()
                    } else {
                        one.label.clone()
                    };
                    (one.value.clone(), label)
                });
                let this = cx.weak_entity();
                let values = values.collect::<Vec<_>>();
                segments(at, &values, &now, ui, move |by, window, cx| {
                    let _ = this.update(cx, |this, cx| this.turn_field(at, by, window, cx));
                })
            }
            _ => {
                let this = cx.weak_entity();
                let values = [("true", "On"), ("false", "Off")]
                    .map(|(value, label)| (value.to_string(), label.to_string()));
                segments(at, &values, &now, ui, move |by, window, cx| {
                    let _ = this.update(cx, |this, cx| this.turn_field(at, by, window, cx));
                })
            }
        };
        let framed = own.input.is_some();
        // Text fields show their hint inside while they are empty.
        let hint = if framed && now.is_empty() {
            String::new()
        } else {
            own.field.hint.clone()
        };
        let suggestions = form.suggestions.iter().enumerate().filter(|_| active);
        let suggestions = suggestions
            .map(|(index, one)| {
                let label = if one.label.is_empty() {
                    &one.value
                } else {
                    &one.label
                };
                row(("suggestion", index), form.picked == Some(index), true, ui)
                    .children(one.icon.as_ref().map(|own| icon(own, label, ui)))
                    .child(div().min_w_0().truncate().child(label.clone()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_right()
                            .text_size(rems(ui.size.small))
                            .opacity(0.8)
                            .child(one.about.clone()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.accept(index, window, cx);
                    }))
            })
            .collect::<Vec<_>>();
        let frame = Field {
            label: own.field.label.clone().into(),
            hint: hint.into(),
            wrong: form.wrong(at, cx),
            required: own.field.required,
            active,
        };
        field(frame, control, framed, ui)
            .when(!suggestions.is_empty(), |field| {
                field.child(
                    div()
                        .id("suggestions")
                        .max_h(rems(ui.size.row * 6.5))
                        .overflow_y_scroll()
                        .outlined(&ui.palette)
                        .border_color(ui.palette.hairline)
                        .children(suggestions),
                )
            })
            .into_any_element()
    }

    pub(super) fn progress_card(&self, id: u64, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let Some(run) = self.running(id) else {
            return div().into_any_element();
        };
        let first = run.messages.len().saturating_sub(12);
        Dialog::new(run.action.label.clone(), 34.)
            .note(
                run.item
                    .as_ref()
                    .map(|item| item.name.clone())
                    .unwrap_or_default(),
            )
            .child(
                div()
                    .p(rems(0.9))
                    .flex()
                    .gap(rems(0.6))
                    .child(spinner("progress", cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .font_family(MONO)
                            .text_size(rems(ui.size.small))
                            .when(run.messages.is_empty(), |lines| lines.child("Working"))
                            .children(
                                run.messages[first..]
                                    .iter()
                                    .cloned()
                                    .map(|line| div().child(line)),
                            ),
                    ),
            )
            .footer(div().flex_1())
            .footer(
                Button::new("stop", "Stop", Kind::Plain)
                    .on_click(cx.listener(|this, _, window, cx| this.stop_shown(window, cx))),
            )
            .footer(
                Button::of(Command::Back, Kind::Plain)
                    .label("Go on without me")
                    .icon(None),
            )
            .into_any_element()
    }

    /// Every theme in its own colors and shapes. The page behind shows the
    /// selected one.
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
                .flex()
                .flex_col()
                .gap(rems(0.35))
                .border_2()
                .border_color(if on {
                    palette.accent
                } else {
                    gpui::transparent_black()
                })
                .rounded(palette.card_corner())
                .cursor(CursorStyle::PointingHand)
                .when(!on, |tile| {
                    tile.hover(move |style| style.bg(palette.raised))
                })
                .child(sample(&Palette::new(theme, palette.dark), ui))
                .child(
                    div()
                        .font_weight(palette.strong())
                        .child(theme.name.clone()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.use_theme(index, window, cx);
                }))
        });
        Dialog::new("Themes", 62.)
            .note(
                self.themes
                    .all
                    .get(selected)
                    .map(|theme| theme.about.clone())
                    .unwrap_or_default(),
            )
            .child(
                div()
                    .id("themes")
                    .overflow_y_scroll()
                    .p(rems(0.6))
                    .flex()
                    .flex_wrap()
                    .gap(rems(0.2))
                    .children(tiles),
            )
            .footer(self.modes(ui, cx))
            .footer(div().flex_1())
            .footer(
                Button::of(Command::Back, Kind::Plain)
                    .label("Keep the old one")
                    .icon(None),
            )
            .footer(
                Button::of(Command::MenuPick, Kind::Primary)
                    .label("Use it")
                    .icon(None)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.use_theme(selected, window, cx);
                    })),
            )
            .into_any_element()
    }

    /// Light or dark, for the dialog of the themes.
    fn modes(&self, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let all = choice::modes(self.config.look.mode);
        let on = all.iter().position(|choice| choice.row.on).unwrap_or(0);
        let values = all.iter().enumerate();
        let values = values
            .map(|(index, choice)| (index.to_string(), choice.row.label.to_string()))
            .collect::<Vec<_>>();
        let this = cx.weak_entity();
        segments(100, &values, &on.to_string(), ui, move |by, window, cx| {
            let pick = all[(on as isize + by) as usize].pick.clone();
            let _ = this.update(cx, |this, cx| this.pick(pick, window, cx));
        })
    }

    /// Every key with what it does, by the place where it works.
    pub fn listed_keys(
        names: &BTreeMap<String, String>,
        cx: &App,
    ) -> Vec<(&'static str, Vec<KeyLine>)> {
        let keymap = &Ui::get(cx).keymap;
        [
            (Where::Always, "Everywhere"),
            (Where::List, "In the list"),
            (Where::Preview, "In the preview"),
            (Where::Menu, "In a menu"),
            (Where::Form, "In a form"),
            (Where::Settings, "In the settings"),
        ]
        .into_iter()
        .map(|(place, name)| {
            // One line per command, with all of its keys.
            let mut lines: Vec<KeyLine> = Vec::new();
            for (_, chord, bound) in keymap.all().filter(|(at, ..)| *at == place) {
                let name = match bound {
                    Bound::Command(command) => command.title().to_string(),
                    Bound::Action(id) => names.get(id).unwrap_or(id).clone(),
                    Bound::Off => continue,
                };
                match lines.iter_mut().find(|(have, _)| *have == name) {
                    Some((_, chords)) => chords.push(chord.clone()),
                    None => lines.push((name, vec![chord.clone()])),
                }
            }
            if place == Where::Preview {
                lines.extend(preview::KEYS.iter().map(|(name, keys)| {
                    let keys = keys.iter().map(|key| key.parse().expect("a key"));
                    (name.to_string(), keys.collect())
                }));
            }
            lines.sort_by(|(left, _), (right, _)| left.cmp(right));
            (name, lines)
        })
        .collect()
    }

    pub(super) fn keys_card(
        &self,
        names: &BTreeMap<String, String>,
        ui: &Ui,
        cx: &App,
    ) -> AnyElement {
        let groups = Self::listed_keys(names, cx)
            .into_iter()
            .map(|(name, lines)| {
                div()
                    .w(rems(18.5))
                    .flex()
                    .flex_col()
                    .gap(rems(0.22))
                    .child(
                        div()
                            .font_weight(ui.palette.strong())
                            .text_color(ui.palette.accent)
                            .child(name),
                    )
                    .children(lines.into_iter().map(|(name, chords)| {
                        div()
                            .flex()
                            .items_center()
                            .gap(rems(0.3))
                            .text_size(rems(ui.size.small + 0.04))
                            .child(div().flex_1().min_w_0().truncate().child(name))
                            .children(chords.iter().map(|key| keycap(key, false, ui)))
                    }))
            });
        Dialog::new("Keys", 62.)
            .note("hold ⌘, ⌥ or ⌃ to see them in place")
            .child(
                div()
                    .id("keys")
                    .overflow_y_scroll()
                    .track_scroll(&self.overlay_scroll)
                    .p(rems(0.9))
                    .flex()
                    .flex_wrap()
                    .gap(rems(1.4))
                    .children(groups),
            )
            .into_any_element()
    }
}

/// A few values side by side. `turn` gets how far the click is from the value
/// that holds now.
pub(super) fn segments(
    id: usize,
    values: &[(String, String)],
    now: &str,
    ui: &Ui,
    turn: impl Fn(isize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let palette = ui.palette;
    let turn = std::rc::Rc::new(turn);
    let at = values.iter().position(|(value, _)| value == now);
    div()
        .flex()
        .children(values.iter().enumerate().map(|(index, (_, label))| {
            let on = Some(index) == at;
            let turn = std::rc::Rc::clone(&turn);
            let by = index as isize - at.unwrap_or(0) as isize;
            div()
                .id((gpui::SharedString::from(format!("segment-{id}")), index))
                .h(rems(1.7))
                .px(rems(0.65))
                .flex()
                .items_center()
                .text_size(rems(ui.size.small + 0.04))
                .border(palette.edge())
                .border_color(palette.line)
                .when(index > 0, |part| part.ml(-palette.edge()))
                .when(index == 0, |part| part.rounded_l(palette.corner()))
                .when(index + 1 == values.len(), |part| {
                    part.rounded_r(palette.corner())
                })
                .cursor(CursorStyle::PointingHand)
                .map(|part| {
                    if on {
                        part.bg(palette.select)
                            .text_color(palette.select_ink)
                            .font_weight(gpui::FontWeight::BOLD)
                    } else {
                        part.hover(move |style| style.bg(palette.raised))
                    }
                })
                .child(label.clone())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    if by != 0 {
                        turn(by, window, cx);
                    }
                })
        }))
        .into_any_element()
}

/// A small page in the colors and shapes of a theme.
pub(super) fn sample(palette: &Palette, ui: &Ui) -> Div {
    let line = |index: usize, name: &'static str| {
        let on = index == 1;
        div()
            .relative()
            .px(rems(0.5))
            .py(rems(0.1))
            .truncate()
            .when(index == 2, |row| row.bg(palette.stripe))
            .when(on, |row| {
                row.bg(palette.select).text_color(palette.select_ink).child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .bottom_0()
                        .w(px(palette.mark.min(4.)))
                        .bg(palette.accent),
                )
            })
            .child(name)
    };
    let _ = ui;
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
        .when(palette.cards, |page| {
            page.child(dots(*palette).absolute().inset_0())
        })
        .child(
            div()
                .relative()
                .outlined(palette)
                .bg(palette.surface)
                .when(palette.cards, |card| {
                    card.shadow(palette.hard_shadow(palette.shadow_offset, palette.shade))
                })
                .overflow_hidden()
                .children(
                    ["ferry-times", "lantern", "tidepool"]
                        .into_iter()
                        .enumerate()
                        .map(|(index, name)| line(index, name)),
                )
                .child(
                    div()
                        .px(rems(0.5))
                        .py(rems(0.2))
                        .flex()
                        .gap(rems(0.4))
                        .child(div().text_color(palette.accent).child("accent"))
                        .child(div().text_color(palette.muted).child("quiet")),
                ),
        )
}
