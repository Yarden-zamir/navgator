//! Draw the page, the footer and what lies above them.

use super::{Again, Done, Form, Menu, Overlay, PaneId, Shell, FADE};
use crate::{
    choice::sign,
    components::{
        field, glyph, icon, keycap, menu, problem_card, row, scrim, spinner, toast, Button, Dialog,
        Field, Kind, MenuRow,
    },
    theme::{dots, Palette, Shapes, MONO},
    ui::{Does, Ui},
};
use gpui::{
    div, prelude::*, px, relative, rems, Animation, AnimationExt, AnyElement, App, Context,
    CursorStyle, Div, DragMoveEvent, Pixels, StyleRefinement, Window,
};
use navgator_core::{
    command::{Bound, Command, Where},
    plugin::FieldKind,
};

/// Below this width in rems there is room for one pane.
const NARROW: f32 = 48.;
/// A list needs no more than this, however wide the screen is.
const LIST: f32 = 46.;

/// The drag of the line between the panes.
#[derive(Clone)]
struct Line;

struct Nothing;

impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn full() -> StyleRefinement {
    StyleRefinement::default().size_full()
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::get(cx).clone();
        let palette = ui.palette;
        let rem = px(ui.rem);
        window.set_rem_size(rem);
        self.page = window.viewport_size().width;
        let page = div()
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .bg(palette.canvas)
            .font_family(palette.sans())
            .text_color(palette.ink)
            .text_size(rems(1.))
            .line_height(relative(1.35))
            .track_focus(&self.root)
            .on_modifiers_changed(cx.listener(Self::modifiers))
            .on_any_mouse_down(cx.listener(|this, _, window, cx| this.keep_focus(window, cx)))
            .when(palette.cards, |page| {
                page.child(dots(palette).absolute().inset_0())
            })
            .child(self.panes(rem, palette, cx))
            .child(self.footer(&ui, cx))
            .children(self.above(&ui, cx))
            .children(self.toast_layer(&ui, cx));
        if self.closing {
            page.with_animation("leave", Animation::new(FADE), |page, t| {
                page.opacity(1. - t)
            })
            .into_any_element()
        } else {
            page.into_any_element()
        }
    }
}

impl Shell {
    /// The width of the list. It never gets too narrow for names.
    fn list_width(&self, rem: Pixels) -> Pixels {
        let width = match self.saved.list {
            Some(share) => self.page * share,
            None => (self.page * 0.38).min(rem * LIST),
        };
        width.max(rem * 24.).min(self.page * 0.75)
    }

    fn panes(&mut self, rem: Pixels, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let narrow = self.page < rem * NARROW;
        let alone = narrow || self.wide;
        let list_width = if alone {
            self.page
        } else {
            self.list_width(rem)
        };
        self.list.update(cx, |list, _| {
            list.width = list_width / rem;
            list.narrow = narrow;
        });
        let shows = |pane: PaneId| !alone || self.pane == pane;
        div()
            .id("panes")
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .when(palette.cards, |panes| panes.pt(rems(0.25)).px(rems(0.25)))
            .on_drag_move::<Line>(cx.listener(|this, event: &DragMoveEvent<Line>, _, cx| {
                let share =
                    (event.event.position.x - event.bounds.left()) / event.bounds.size.width;
                this.saved.list = Some(share.clamp(0.12, 0.75));
                cx.notify();
            }))
            .on_drop::<Line>(cx.listener(|this, _, window, cx| {
                if let Err(problem) = this.saved.save(&this.host) {
                    this.trouble(problem, window, cx);
                }
            }))
            .when(shows(PaneId::List), |panes| {
                panes.child(
                    div()
                        .flex_none()
                        .h_full()
                        .w(list_width)
                        .when(alone, |pane| pane.w_full())
                        .child(self.list.clone().cached(full())),
                )
            })
            .when(!alone, |panes| panes.child(self.line(palette, cx)))
            .when(shows(PaneId::Preview), |panes| {
                panes.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(self.preview.clone().cached(full())),
                )
            })
    }

    /// A thin line with a wider area to grab. Two clicks restore it.
    fn line(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .flex_none()
            .h_full()
            .when(!palette.cards, |line| line.w(px(1.)).bg(palette.hairline))
            .child(
                div()
                    .id("line")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(-4.))
                    .w(px(9.))
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_drag(Line, |_, _, _, cx| cx.new(|_| Nothing))
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.saved.list = None;
                            if let Err(problem) = this.saved.save(&this.host) {
                                this.trouble(problem, window, cx);
                            }
                            cx.notify();
                        }
                    })),
            )
    }

    // -------------------------------------------------------------- footer

    fn footer(&self, ui: &Ui, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = ui.palette;
        // All keys must show, so this one grows over the panes when it has to.
        let held = (ui.held.is_some() && self.overlay.is_none()).then(|| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .min_h(rems(ui.size.footer))
                .px(rems(ui.size.pane + 0.1))
                .py(rems(0.3))
                .flex()
                .flex_wrap()
                .items_center()
                .gap_x(rems(0.95))
                .gap_y(rems(0.35))
                .bg(palette.bar)
                .border_t_1()
                .border_color(palette.hairline)
                .children(self.held_keys(ui))
        });
        let left = self.hints(cx);
        let catalog = self.host.catalog();
        let loading = catalog
            .sources
            .iter()
            .filter(|source| source.loading)
            .map(|source| match source.items {
                0 => source.source.clone(),
                items => format!("{} {items}", source.source),
            })
            .collect::<Vec<_>>()
            .join(" · ");
        let sources = catalog
            .sources
            .iter()
            .filter_map(|source| Some((source.source.clone(), source.problem.clone()?)));
        let plugins = self
            .host
            .plugins()
            .filter_map(|info| Some((info.name.clone(), info.problem.clone()?)));
        let troubles = sources
            .chain(plugins)
            .enumerate()
            .map(|(index, (name, problem))| {
                Button::new(format!("source-{index}"), name, Kind::Tool)
                    .icon(sign("\u{f071}"))
                    .label(problem.title.clone())
                    .title("Read why")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let overlay = Overlay::Problem(problem.clone(), Again::Look);
                        this.show_overlay(overlay, window, cx);
                    }))
            })
            .collect::<Vec<_>>();
        div()
            .relative()
            .flex_none()
            .h(rems(ui.size.footer))
            .px(rems(ui.size.pane + 0.1))
            .flex()
            .items_center()
            .gap(rems(0.5))
            .text_size(rems(ui.size.small))
            .when(!palette.cards, |footer| {
                footer
                    .bg(palette.bar)
                    .border_t_1()
                    .border_color(palette.hairline)
            })
            .text_color(palette.bar_ink)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(rems(1.35))
                    .overflow_hidden()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(rems(0.95))
                    .gap_y(rems(0.5))
                    .children(left),
            )
            .children(troubles)
            .children((!loading.is_empty()).then(|| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.3))
                    .text_color(palette.muted)
                    .child(spinner("loading", cx))
                    .child(loading)
            }))
            .children(self.busy().then(|| spinner("busy", cx)))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .child(Button::of(Command::Commands, Kind::Tool))
                    .child(Button::of(Command::Themes, Kind::Tool))
                    .child(Button::of(Command::Keys, Kind::Tool))
                    .child(Button::of(Command::Settings, Kind::Tool)),
            )
            .children(held)
    }

    fn hints(&self, cx: &Context<Self>) -> Vec<AnyElement> {
        if self.overlay.is_some() {
            return Vec::new();
        }
        let hint = |command: Command| Button::of(command, Kind::Hint);
        let mut hints = Vec::new();
        let list = self.list.read(cx);
        if self.pane == PaneId::List {
            let label = match (&self.target, self.actions.first(), list.choice()) {
                (_, _, Some(_)) => "Do it".to_string(),
                (Some(_), _, _) if self.picking.is_some() => {
                    "Give the path to the shell".to_string()
                }
                (Some(target), ..) if target.kind == "group" => "Fold or unfold".to_string(),
                (Some(_), Some(action), _) => action.label.clone(),
                _ => Command::Open.title().to_string(),
            };
            hints.push(hint(Command::Open).label(label));
        } else {
            hints.push(hint(Command::Back).label("Back to the list"));
        }
        hints.push(hint(Command::Actions));
        hints.push(hint(Command::Create));
        if self.pane == PaneId::List {
            if list
                .row_at(list.at)
                .is_some_and(|row| row.open == Some(true))
            {
                hints.push(hint(Command::Fold).label("Fold"));
            } else if list
                .row_at(list.at)
                .is_some_and(|row| row.open == Some(false))
            {
                hints.push(hint(Command::Unfold).label("Unfold"));
            }
            hints.push(hint(Command::NextPane).label("Preview"));
        } else {
            hints.push(hint(Command::NextTab));
        }
        hints.push(hint(Command::CopyPath));
        hints.push(hint(Command::EditTags).label("Tags"));
        hints
            .into_iter()
            .map(IntoElement::into_any_element)
            .collect()
    }

    /// Every key that uses the modifiers that are down.
    fn held_keys(&self, ui: &Ui) -> Vec<AnyElement> {
        let place = match self.pane {
            PaneId::List => Where::List,
            PaneId::Preview => Where::Preview,
        };
        let mut seen = std::collections::HashSet::new();
        let mut keys = ui
            .keymap
            .all()
            .filter(|(at, chord, _)| (*at == place || *at == Where::Always) && ui.lit(chord))
            .filter_map(|(_, _, bound)| match bound {
                Bound::Command(command) => Some((Does::Command(*command), *command as usize)),
                Bound::Action(id) => {
                    let action = self.actions.iter().find(|action| action.id == *id)?;
                    Some((action.clone().into(), usize::MAX))
                }
                Bound::Off => None,
            })
            .filter(|(does, _)| seen.insert(does.id()))
            .collect::<Vec<_>>();
        keys.sort_by_key(|(_, order)| *order);
        if keys.is_empty() {
            return vec![div()
                .text_color(ui.palette.muted)
                .child("No keys with this")
                .into_any_element()];
        }
        keys.into_iter()
            .map(|(does, _)| Button::of(does, Kind::Hint).into_any_element())
            .collect()
    }

    // --------------------------------------------------------------- above

    fn toast_layer(&self, ui: &Ui, cx: &mut Context<Self>) -> Option<AnyElement> {
        let note = self.toast.as_ref()?;
        let card = toast(note.text.clone(), note.problem.is_some(), ui).on_click(cx.listener(
            |this, _, window, cx| {
                let problem = this.toast.take().and_then(|toast| toast.problem);
                match problem {
                    // Nothing that the user works on goes away for it.
                    Some(problem) if this.overlay.is_none() => {
                        this.show_overlay(Overlay::Problem(problem, Again::No), window, cx);
                    }
                    _ => cx.notify(),
                }
            },
        ));
        Some(
            div()
                .absolute()
                .bottom(rems(ui.size.footer + 0.9))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }

    fn above(&self, ui: &Ui, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = match self.overlay.as_ref()? {
            Overlay::Menu(menu) => self.menu_card(menu, ui, cx),
            Overlay::Themes(at) => self.themes_card(*at, ui, cx),
            Overlay::Form(form) => self.form_card(form, ui, cx),
            Overlay::Confirm(action, item, _) => Dialog::new(action.label.clone(), 30.)
                .note(
                    item.as_ref()
                        .map(|item| item.name.clone())
                        .unwrap_or_default(),
                )
                .child(
                    div()
                        .p(rems(0.9))
                        .child(action.confirm.clone().unwrap_or_default()),
                )
                .footer(div().flex_1())
                .footer(
                    Button::of(Command::Back, Kind::Plain)
                        .label("Cancel")
                        .icon(None),
                )
                .footer(
                    Button::of(Command::Confirm, Kind::Danger)
                        .label(action.label.clone())
                        .icon(None)
                        .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                )
                .into_any_element(),
            Overlay::Progress(id) => self.progress_card(*id, ui, cx),
            Overlay::Problem(problem, again) => {
                let (this, again) = (cx.weak_entity(), again.clone());
                let run = (!matches!(again, Again::No)).then(|| {
                    Box::new(move |window: &mut Window, cx: &mut App| {
                        let _ = this.update(cx, |this, cx| {
                            this.close(window, cx);
                            this.again(again.clone(), window, cx);
                        });
                    }) as Box<dyn Fn(&mut Window, &mut App)>
                });
                Dialog::new("That did not work", 38.)
                    .child(
                        div()
                            .id("problem")
                            .p(rems(0.8))
                            .overflow_y_scroll()
                            .track_scroll(&self.overlay_scroll)
                            .child(problem_card(problem, run, ui)),
                    )
                    .into_any_element()
            }
            Overlay::Keys => self.keys_card(ui),
            Overlay::Settings => self.settings_card(ui, cx),
        };
        Some(scrim(card, ui).into_any_element())
    }

    fn menu_card(&self, open: &Menu, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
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

    fn form_card(&self, form: &Form, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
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
                            .map(|problem| problem_card(problem, None, ui)),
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
            required: own.field.required && matches!(form.done, Done::Action(_) | Done::Source(_)),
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

    fn progress_card(&self, id: u64, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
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
    fn themes_card(&self, selected: usize, ui: &Ui, cx: &mut Context<Self>) -> AnyElement {
        let palette = ui.palette;
        let tiles = self.themes.iter().enumerate().map(|(index, theme)| {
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

    fn keys_card(&self, ui: &Ui) -> AnyElement {
        let places = [
            (Where::Always, "Everywhere"),
            (Where::List, "In the list"),
            (Where::Preview, "In the preview"),
            (Where::Menu, "In a menu"),
            (Where::Form, "In a form"),
        ];
        let groups = places.into_iter().map(|(place, name)| {
            // One line per command, with all of its keys.
            let mut lines: Vec<(String, Vec<_>)> = Vec::new();
            for (_, chord, bound) in ui.keymap.all().filter(|(at, ..)| *at == place) {
                let name = match bound {
                    Bound::Command(command) => command.title().to_string(),
                    Bound::Action(id) => self
                        .config
                        .actions
                        .iter()
                        .find(|action| action.id == *id)
                        .map_or_else(|| id.clone(), |action| action.label.clone()),
                    Bound::Off => continue,
                };
                match lines.iter_mut().find(|(have, _)| *have == name) {
                    Some((_, chords)) => chords.push(chord),
                    None => lines.push((name, vec![chord])),
                }
            }
            lines.sort_by(|(left, _), (right, _)| left.cmp(right));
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
                        .children(chords.into_iter().map(|key| keycap(key, false, ui)))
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
fn sample(palette: &Palette, ui: &Ui) -> Div {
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

/// The icon of a source of problems, for the settings.
pub(super) fn source_sign(bad: bool) -> Option<navgator_core::item::Icon> {
    sign(if bad { "\u{f071}" } else { "\u{f1c0}" })
}
