//! Draw the page, the footer and what lies above them.

use super::{Again, Lead, Overlay, PaneId, Shell, FADE};
use crate::{
    choice::sign,
    components::{problem_card, scrim, spinner, toast, Button, Dialog, Kind, TabDrag},
    platform,
    preview::rows::To,
    theme::{dots, Palette, Shapes},
    ui::{Does, Ui},
};
use gpui::{
    div, prelude::*, px, relative, rems, Animation, AnimationExt, AnyElement, App, Context,
    CursorStyle, DragMoveEvent, Entity, Pixels, StyleRefinement, Window,
};
use navgator_core::command::{Bound, Command, Where};

/// Below this width in rems there is room for one pane.
const NARROW: f32 = 48.;
/// A list needs no more than this, however wide the screen is.
const LIST: f32 = 46.;
/// Longer lines are hard to follow from the name to the control.
const SETTINGS: f32 = 64.;

/// The drag of the line between the panes.
#[derive(Clone)]
struct Line;

/// The drag of the line between the two rows of previews.
#[derive(Clone)]
struct RowLine;

/// The share of the upper row, until the user drags the line.
const UPPER: f32 = 0.6;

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
        let alone = self.wide || self.page < rem * NARROW;
        let covered = self.overlay.is_some() || (alone && self.pane == PaneId::List);
        // It can end anywhere, also outside of the panes.
        if self.sizing && !cx.has_active_drag() {
            self.sizing = false;
            cx.defer_in(window, |this, window, cx| this.save_sizes(window, cx));
        }
        platform::make_room(covered, self.toast.is_some() || ui.held.is_some());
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
            .children(self.above(&ui, window, cx))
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
        let shows = |list: bool| !alone || (self.pane == PaneId::List) == list;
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
                this.sizing = true;
                cx.notify();
            }))
            .when(shows(true), |panes| {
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
            .when(shows(false), |panes| {
                panes.child(self.previews(palette, cx))
            })
    }

    /// The upper row, and the lower one when it has something.
    fn previews(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let two = self.has_below(cx);
        let bare = self.skips_upper(cx);
        let target = !two && self.preview.read(cx).dragging && cx.has_active_drag();
        let share = self.saved.rows.unwrap_or(UPPER);
        let pane = |preview: &Entity<crate::preview::PreviewPane>, share: f32| {
            div()
                .flex_basis(relative(share))
                .flex_grow(share)
                .flex_shrink(1.)
                .min_h_0()
                .w_full()
                .child(preview.clone().cached(full()))
        };
        div()
            .id("previews")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .on_drag_move::<RowLine>(cx.listener(|this, event: &DragMoveEvent<RowLine>, _, cx| {
                let share =
                    (event.event.position.y - event.bounds.top()) / event.bounds.size.height;
                this.saved.rows = Some(share.clamp(0.15, 0.85));
                this.sizing = true;
                cx.notify();
            }))
            .map(|rows| match bare {
                // Its header still has the name of the item and the tools.
                true => rows.child(
                    div()
                        .flex_none()
                        .w_full()
                        .h(rems(Ui::get(cx).size.header + 0.6))
                        .child(self.preview.clone().cached(full())),
                ),
                false => rows.child(pane(&self.preview, if two { share } else { 1. })),
            })
            // Where a second row would be.
            .when(target, |rows| {
                rows.child(
                    div()
                        .id("new-row")
                        .flex_none()
                        .h(relative(0.3))
                        .m(rems(0.5))
                        .flex()
                        .items_center()
                        .justify_center()
                        .border_2()
                        .border_dashed()
                        .border_color(palette.accent)
                        .rounded(palette.card_corner())
                        .text_color(palette.muted)
                        .child("Drop it here for a second row")
                        .drag_over::<TabDrag>(move |style, _, _, _| {
                            style.bg(palette.accent.opacity(0.2))
                        })
                        .on_drop(cx.listener(|this, drag: &TabDrag, _, cx| {
                            this.preview.update(cx, |preview, cx| {
                                preview.shift_tab(&drag.key, &To::Last { below: true }, true, cx);
                            });
                        })),
                )
            })
            .when(two, |rows| {
                rows.children((!bare).then(|| self.row_line(palette, cx)))
                    .child(pane(&self.below, if bare { 1. } else { 1. - share }))
            })
    }

    fn save_sizes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Err(problem) = self.saved.save(&self.host) {
            self.trouble(problem, window, cx);
        }
    }

    /// As [`Self::line`], between the rows.
    fn row_line(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .relative()
            .flex_none()
            .w_full()
            .when(!palette.cards, |line| line.h(px(1.)).bg(palette.hairline))
            .child(
                div()
                    .id("row-line")
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(-4.))
                    .h(px(9.))
                    .cursor(CursorStyle::ResizeUpDown)
                    .on_drag(RowLine, |_, _, _, cx| cx.new(|_| Nothing))
                    .on_click(cx.listener(|this, event: &gpui::ClickEvent, window, cx| {
                        if event.click_count() == 2 {
                            this.saved.rows = None;
                            this.save_sizes(window, cx);
                            cx.notify();
                        }
                    })),
            )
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
                            this.save_sizes(window, cx);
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
                        let overlay = Overlay::Problem(problem.clone(), None, Again::Look);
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
                    // A border paints over what is inside: here, over the keys.
                    .border_color(match held {
                        Some(_) => gpui::transparent_black(),
                        None => palette.hairline,
                    })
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
        let hints = self.hinted(cx).into_iter();
        hints
            .map(|(command, label)| {
                Button::of(command, Kind::Hint)
                    .label(label)
                    .into_any_element()
            })
            .collect()
    }

    /// What the footer offers, in the words of the moment.
    pub fn hinted(&self, cx: &App) -> Vec<(Command, String)> {
        if self.overlay.is_some() {
            return Vec::new();
        }
        let own = |command: Command| (command, command.title().to_string());
        let named = |command: Command, label: &str| (command, label.to_string());
        let list = self.list.read(cx);
        if list.editing().is_some() {
            return vec![
                named(Command::Confirm, "Save"),
                named(Command::Back, "Cancel"),
            ];
        }
        if !self.many.is_empty() && self.pane == PaneId::List {
            let count = self.many.len();
            let first = self.common.first();
            let first = first.map(|one| named(Command::Open, &format!("{} · {count}", one.label)));
            return first
                .into_iter()
                .chain([
                    named(Command::Actions, "For all of them"),
                    named(Command::EditTags, "Tags"),
                    named(Command::Copy, "Copy paths"),
                    named(Command::Back, "Select only one"),
                ])
                .collect();
        }
        let mut hints = Vec::new();
        let target = self.target.as_ref();
        if self.pane != PaneId::List {
            hints.push(named(Command::Back, "Back to the list"));
        } else if list.choice().is_some() {
            hints.push(named(Command::Open, "Do it"));
        } else if let Some(target) = target {
            let first = self.actions.first();
            let label = if self.picking.is_some() {
                Some("Give the path to the shell")
            } else if target.kind == "group" {
                Some("Fold or unfold")
            } else {
                first.map(|action| action.label.as_str())
            };
            hints.extend(label.map(|label| named(Command::Open, label)));
        }
        if target.is_some() {
            hints.push(own(Command::Actions));
        }
        hints.push(own(Command::Create));
        let open = list.row_at(list.at).and_then(|row| row.open);
        if self.pane == PaneId::List && open == Some(true) {
            hints.push(named(Command::Fold, "Fold"));
        }
        if target.is_some() {
            if self.pane == PaneId::List {
                let label = match open {
                    Some(false) => "Unfold",
                    _ => "Preview",
                };
                hints.push(named(Command::LookInside, label));
            } else {
                hints.push(own(Command::NextTab));
            }
            if target.is_some_and(|item| item.path.is_some() || item.url.is_some()) {
                let row = self.pane != PaneId::List
                    && self.preview_of(self.pane).read(cx).row_text().is_some();
                let label = if row { "Copy the row" } else { "Copy path" };
                hints.push(named(Command::Copy, label));
            }
            hints.push(named(Command::EditTags, "Tags"));
        }
        hints
    }

    /// Every key that uses the modifiers that are down.
    fn held_keys(&self, ui: &Ui) -> Vec<AnyElement> {
        let place = match self.pane {
            PaneId::List => Where::List,
            _ => Where::Preview,
        };
        let mut seen = std::collections::HashSet::new();
        let mut keys = ui
            .keymap
            .all()
            .filter(|(at, chord, _)| (*at == place || *at == Where::Always) && ui.lit(chord))
            .filter_map(|(_, _, bound)| match bound {
                // The tabs show these themselves.
                Bound::Command(command) if Command::TABS.contains(command) => None,
                Bound::Command(command) => Some((Does::Command(*command), *command as usize)),
                Bound::Action(id) => {
                    let action = self.actions.iter().find(|action| action.id == *id)?;
                    let does = Does::action(action.clone(), self.target.clone());
                    Some((does, usize::MAX))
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
        let leads = match note.lead {
            Lead::Nowhere => None,
            Lead::Problem(..) => Some("Why"),
            Lead::Item(_) => Some("Show it"),
            Lead::Start(..) => Some("Go on"),
            Lead::Moved(..) => None,
        };
        let levels = match &note.lead {
            Lead::Moved(moved, item) => self
                .host
                .levels(item)
                .into_iter()
                .enumerate()
                .map(|(at, (level, name))| {
                    let on = level == moved.level;
                    let kind = if on { Kind::Primary } else { Kind::Plain };
                    Button::new(format!("level-{at}"), name.clone(), kind).on_click(cx.listener(
                        move |this, _, window, cx| this.move_for(&level, &name, window, cx),
                    ))
                })
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        };
        let card = toast(
            note.text.clone(),
            matches!(note.lead, Lead::Problem(..)),
            ui,
        )
        .children(leads.map(|text| {
            div()
                .flex_none()
                .font_weight(gpui::FontWeight::BOLD)
                .underline()
                .child(text)
        }))
        .children(levels)
        .on_click(cx.listener(|this, _, window, cx| this.read_toast(window, cx)));
        // Above the footer, also that of the settings.
        let above = if matches!(self.overlay, Some(Overlay::Settings(_))) {
            ui.size.footer + 1.4
        } else {
            0.9
        };
        Some(
            div()
                .absolute()
                .bottom(rems(ui.size.footer + above))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(card)
                .into_any_element(),
        )
    }

    fn above(&self, ui: &Ui, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = match self.overlay.as_ref()? {
            Overlay::Menu(menu) if menu.place.is_some() => {
                return Some(self.context_card(menu, ui, window, cx));
            }
            Overlay::Menu(menu) => self.menu_card(menu, ui, cx),
            Overlay::Actions(menu) => self.action_menu_card(menu, ui, cx),
            Overlay::Themes(at) => self.themes_card(*at, ui, cx),
            Overlay::Form(form) | Overlay::Create(form) => self.form_card(form, ui, cx),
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
            Overlay::Many(jobs) => {
                let label = jobs.first().map(|(action, _)| action.label.clone());
                let label = label.unwrap_or_default();
                Dialog::new(label.clone(), 34.)
                    .note(format!("{} items", jobs.len()))
                    .child(
                        div()
                            .id("many")
                            .p(rems(0.9))
                            .overflow_y_scroll()
                            .track_scroll(&self.overlay_scroll)
                            .flex()
                            .flex_col()
                            .gap(rems(0.25))
                            .children(super::many::told(jobs)),
                    )
                    .footer(div().flex_1())
                    .footer(
                        Button::of(Command::Back, Kind::Plain)
                            .label("Cancel")
                            .icon(None),
                    )
                    .footer(
                        Button::of(Command::Confirm, Kind::Danger)
                            .label(format!("{label}: all {}", jobs.len()))
                            .icon(None)
                            .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                    )
                    .into_any_element()
            }
            Overlay::Progress(id) => self.progress_card(*id, ui, cx),
            Overlay::Batch(id) => self.batch_card(*id, ui, cx),
            Overlay::Problem(problem, about, again) => {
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
                            .child(problem_card(problem, about.as_ref(), run, ui)),
                    )
                    .into_any_element()
            }
            Overlay::Keys(names) => self.keys_card(names, ui, cx),
            Overlay::Settings(page) => return Some(self.beside(page.clone(), ui)),
        };
        Some(scrim(card, ui).into_any_element())
    }

    /// The settings cover the preview. The list stays in sight and scrolls, and
    /// a click on it closes them.
    fn beside(&self, page: Entity<super::Page>, ui: &Ui) -> AnyElement {
        let rem = px(ui.rem);
        let palette = ui.palette;
        let narrow = self.page < rem * NARROW;
        let list = if narrow { px(0.) } else { self.list_width(rem) };
        let gap = rem * 0.35;
        let width = (self.page - list - gap * 2.).min(rem * SETTINGS);
        div()
            .id("beside")
            .absolute()
            .inset_0()
            .block_mouse_except_scroll()
            .on_click(|_, window, cx| Ui::run(&Command::Back.into(), window, cx))
            // Nothing of the preview peeks out around the card.
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom(rems(ui.size.footer))
                    .left(list)
                    .bg(palette.canvas),
            )
            .child(
                div()
                    .absolute()
                    .top(gap)
                    .bottom(rems(ui.size.footer) + rems(0.35))
                    .left(list + gap)
                    .w(width)
                    .occlude()
                    .card(&palette)
                    .overflow_hidden()
                    .child(page),
            )
            .into_any_element()
    }
}
