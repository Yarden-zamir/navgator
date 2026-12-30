//! Draw the page, the footer and what lies above them.

use super::{panel::FADE, Failure, Job, Lead, Overlay, PaneId, Shell};
use crate::{
    choice::sign,
    components::{scrim, spinner, toast, Button, Kind, TabDrag},
    platform,
    preview::{rows::To, PreviewPane},
    theme::{dots, Palette, Shapes},
    ui::{Does, Ui},
};
use gpui::{
    div, prelude::*, px, relative, rems, Animation, AnimationExt, AnyElement, App, Context,
    CursorStyle, DragMoveEvent, Entity, Pixels, StyleRefinement, Window,
};
use navgator_core::{
    command::{Bound, Command, Where},
    item::kind,
    plugin::Action,
    problem::Problem,
};

/// Below this width in rems there is room for one pane.
const NARROW: f32 = 48.;
/// A list needs no more than this, however wide the screen is.
const LIST: f32 = 46.;
/// Longer lines are hard to follow from the name to the control.
const SETTINGS: f32 = 64.;

/// The share of the upper row, until the user drags the line.
const UPPER: f32 = 0.6;

/// The drag of a line: the one between the list and the previews, or the one
/// between their two rows. Nothing hangs at the pointer.
#[derive(Clone, Copy, PartialEq)]
enum Line {
    Panes,
    Rows,
}

impl Render for Line {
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
            self.save_sizes(cx);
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
            .when(palette.cards, |page| page.child(dots(palette).cover()))
            .child(self.panes(rem, palette, cx))
            .child(self.footer(&ui, cx))
            .children(self.above(&ui, window, cx))
            .children(self.toast_layer(&ui, cx));
        if self.closing {
            page.with_animation("leave", Animation::new(FADE), |page, t| page.opacity(1. - t))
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
        let list_width = if alone { self.page } else { self.list_width(rem) };
        self.list.update(cx, |list, _| {
            list.width = list_width / rem;
        });
        let shows = |list: bool| !alone || (self.pane == PaneId::List) == list;
        div()
            .id("panes")
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .when(palette.cards, |panes| panes.pt(rems(0.25)).px(rems(0.25)))
            .on_drag_move(cx.listener(|this, drag, _, cx| this.drag_line(Line::Panes, drag, cx)))
            .when(shows(true), |panes| {
                let list = self.list.clone().cached(full());
                let pane =
                    div().flex_none().h_full().w(list_width).when(alone, |pane| pane.w_full());
                panes.child(pane.child(list))
            })
            .when(!alone, |panes| panes.child(self.line(Line::Panes, palette, cx)))
            .when(shows(false), |panes| panes.child(self.previews_pane(palette, cx)))
    }

    /// The upper row, and the lower one when it has something.
    fn previews_pane(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let two = self.has_below(cx);
        let bare = self.skips_upper(cx);
        let target = !two && self.preview.read(cx).dragging && cx.has_active_drag();
        let share = match self.saved.rows.unwrap_or(UPPER) {
            _ if bare => 0.,
            share if two => share,
            _ => 1.,
        };
        let row = |preview: &Entity<PreviewPane>, share: f32| {
            let row = div().w_full().child(preview.clone().cached(full()));
            row.flex_basis(relative(share)).flex_grow(share).flex_shrink(1.).min_h_0()
        };
        // Its header still has the name of the item and the tools.
        let header = rems(Ui::get(cx).size.header + 0.6);
        let upper = match bare {
            true => div().flex_none().w_full().h(header).child(self.preview.clone().cached(full())),
            false => row(&self.preview, share),
        };
        div()
            .id("previews")
            .rest()
            .h_full()
            .flex()
            .flex_col()
            .on_drag_move(cx.listener(|this, drag, _, cx| this.drag_line(Line::Rows, drag, cx)))
            .child(upper)
            .when(target, |rows| rows.child(self.new_row(palette, cx)))
            .when(two && !bare, |rows| rows.child(self.line(Line::Rows, palette, cx)))
            .when(two, |rows| rows.child(row(&self.below, 1. - share)))
    }

    /// Where a second row would be.
    fn new_row(&self, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("new-row")
            .flex_none()
            .h(relative(0.3))
            .m(rems(0.5))
            .middle()
            .border_2()
            .border_dashed()
            .border_color(palette.accent)
            .rounded(palette.card_corner())
            .text_color(palette.muted)
            .child("Drop it here for a second row")
            .drag_over::<TabDrag>(move |style, _, _, _| style.bg(palette.accent.opacity(0.2)))
            .on_drop(cx.listener(|this, drag: &TabDrag, _, cx| {
                this.preview.update(cx, |preview, cx| {
                    preview.shift_tab(&drag.key, &To::Last { below: true }, true, cx);
                });
            }))
    }

    /// The panes hear of each drag, and so do the rows in them. `line` is the
    /// one that is measured here.
    fn drag_line(&mut self, line: Line, event: &DragMoveEvent<Line>, cx: &mut Context<Self>) {
        if *event.drag(cx) != line {
            return;
        }
        let (at, room) = (event.event.position, event.bounds);
        match line {
            Line::Panes => {
                let share = (at.x - room.left()) / room.size.width;
                self.saved.list = Some(share.clamp(0.12, 0.75));
            }
            Line::Rows => {
                let share = (at.y - room.top()) / room.size.height;
                self.saved.rows = Some(share.clamp(0.15, 0.85));
            }
        }
        self.sizing = true;
        cx.notify();
    }

    fn save_sizes(&mut self, cx: &mut Context<Self>) {
        self.check(self.saved.save(&self.host), cx);
    }

    /// A thin line with a wider area to grab. Two clicks restore it.
    fn line(&self, line: Line, palette: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (thin, grab) = (div().relative().flex_none(), div().absolute());
        let (thin, grab) = match line {
            Line::Panes => (
                thin.h_full().when(!palette.cards, |line| line.w(px(1.))),
                grab.top_0()
                    .bottom_0()
                    .left(px(-4.))
                    .w(px(9.))
                    .cursor(CursorStyle::ResizeLeftRight),
            ),
            Line::Rows => (
                thin.w_full().when(!palette.cards, |line| line.h(px(1.))),
                grab.left_0().right_0().top(px(-4.)).h(px(9.)).cursor(CursorStyle::ResizeUpDown),
            ),
        };
        let restore = move |this: &mut Self,
                            event: &gpui::ClickEvent,
                            _: &mut Window,
                            cx: &mut Context<Self>| {
            if event.click_count() == 2 {
                match line {
                    Line::Panes => this.saved.list = None,
                    Line::Rows => this.saved.rows = None,
                }
                this.save_sizes(cx);
                cx.notify();
            }
        };
        thin.when(!palette.cards, |line| line.bg(palette.hairline)).child(
            grab.id(("line", line as usize))
                .on_drag(line, |line, _, _, cx| cx.new(|_| *line))
                .on_click(cx.listener(restore)),
        )
    }

    // -------------------------------------------------------------- footer

    fn footer(&self, ui: &Ui, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = ui.palette;
        let side = ui.size.pane + 0.1;
        // All keys must show, so this one grows over the panes when it has to.
        let held = (ui.held.is_some() && self.overlay.is_none()).then(|| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .min_h(rems(ui.size.footer))
                .pad(side, 0.3)
                .across(0.95)
                .flex_wrap()
                .gap_y(rems(0.35))
                .bg(palette.bar)
                .border_t_1()
                .border_color(palette.hairline)
                .children(self.held_keys(ui))
        });
        // A border paints over what is inside: here, over the keys.
        let edge = if held.is_some() { gpui::transparent_black() } else { palette.hairline };
        let hints = self.hinted(cx).into_iter();
        let hints = hints.map(|(command, label)| Button::of(command, Kind::Hint).label(label));
        let catalog = self.host.catalog();
        let loading = catalog.sources.iter().filter(|source| source.loading);
        let loading = loading.map(|source| match source.items {
            0 => source.source.clone(),
            items => format!("{} {items}", source.source),
        });
        let loading = loading.collect::<Vec<_>>().join(" · ");
        let tools = [Command::Commands, Command::Themes, Command::Keys, Command::Settings];
        div()
            .relative()
            .flex_none()
            .h(rems(ui.size.footer))
            .px(rems(side))
            .across(0.5)
            .small(ui)
            .when(!palette.cards, |bar| bar.bg(palette.bar).border_t_1().border_color(edge))
            .text_color(palette.bar_ink)
            .child(
                div()
                    .rest()
                    .h(rems(1.35))
                    .overflow_hidden()
                    .across(0.95)
                    .flex_wrap()
                    .gap_y(rems(0.5))
                    .children(hints),
            )
            .children(self.broken(cx))
            .when(!loading.is_empty(), |bar| {
                let loading =
                    div().flex_none().across(0.3).child(spinner("loading", cx)).child(loading);
                bar.child(loading.text_color(palette.muted))
            })
            .children((!self.runs.is_empty()).then(|| spinner("busy", cx)))
            .child(div().flex_none().flex().children(tools.map(|one| Button::of(one, Kind::Tool))))
            .children(held)
    }

    /// The sources and the plugins that failed, each with its reason.
    fn broken(&self, cx: &mut Context<Self>) -> Vec<Button> {
        let catalog = self.host.catalog();
        let sources = catalog.sources.iter().map(|one| (one.source.clone(), one.problem.clone()));
        let plugins = self.host.plugins().map(|info| (info.name, info.problem));
        let broken = sources.chain(plugins).filter_map(|(name, why)| Some((name, why?)));
        let button = |(index, (name, problem)): (usize, (String, Problem))| {
            Button::new(format!("source-{index}"), name, Kind::Tool)
                .icon(sign("\u{f071}"))
                .label(problem.title.clone())
                .title("Read why")
                .on_click(cx.listener(move |this, _, window, cx| {
                    let again = vec![Job::new(Action::command(Command::Refresh), None)];
                    let failure =
                        Failure { problem: problem.clone(), item: None, again, together: false };
                    this.show_overlay(Overlay::Problem(failure), window, cx);
                }))
        };
        broken.enumerate().map(button).collect()
    }

    /// What the footer offers, in the words of the moment.
    pub fn hinted(&self, cx: &App) -> Vec<(Command, String)> {
        let hint = |command: Command, label: &str| (command, label.to_string());
        let own = |command: Command| hint(command, command.title());
        let list = self.list.read(cx);
        if self.overlay.is_some() {
            return Vec::new();
        }
        if list.editing().is_some() {
            return vec![hint(Command::Confirm, "Save"), hint(Command::Back, "Cancel")];
        }
        let in_list = self.pane == PaneId::List;
        let mut hints = Vec::new();
        if in_list && !self.many.is_empty() {
            let count = self.many.len();
            let first = self.common.first();
            hints.extend(first.map(|one| (Command::Open, format!("{} · {count}", one.label))));
            hints.extend([
                hint(Command::Actions, "For all of them"),
                hint(Command::EditTags, "Tags"),
                hint(Command::Copy, "Copy paths"),
                hint(Command::Back, "Select only one"),
            ]);
            return hints;
        }
        let target = self.target.as_ref();
        if !in_list {
            hints.push(hint(Command::Back, "Back to the list"));
            if self.about_row(cx).is_some() {
                let first = self.actions.first().map(|action| match action.hint.as_str() {
                    "" => action.label.clone(),
                    hint => format!("{} \u{b7} {hint}", action.label),
                });
                hints.extend(first.map(|label| (Command::Open, label)));
            }
        } else if list.choice().is_some() {
            hints.push(hint(Command::Open, "Do it"));
        } else if let Some(target) = target {
            let first = self.actions.first().map(|action| match action.hint.as_str() {
                "" => action.label.clone(),
                hint => format!("{} \u{b7} {hint}", action.label),
            });
            let first = first.as_deref();
            let label = match target.kind.as_str() {
                _ if self.is_picking() => Some("Give the path to the shell"),
                kind::GROUP | kind::SHELF => Some("Fold or unfold"),
                _ => first,
            };
            hints.extend(label.map(|label| hint(Command::Open, label)));
        }
        hints.extend(target.map(|_| own(Command::Actions)));
        hints.push(own(Command::Create));
        let open = list.row_at(list.at).and_then(|row| row.open);
        if in_list && open == Some(true) {
            hints.push(hint(Command::Fold, "Fold"));
        }
        let Some(target) = target else { return hints };
        hints.push(match open {
            _ if !in_list => own(Command::NextTab),
            Some(false) => hint(Command::LookInside, "Unfold"),
            _ => hint(Command::LookInside, "Preview"),
        });
        if target.path.is_some() || target.url.is_some() {
            let row = self.row_text(cx).is_some();
            hints.push(hint(Command::Copy, if row { "Copy the row" } else { "Copy path" }));
        }
        hints.push(hint(Command::EditTags, "Tags"));
        hints
    }

    /// Every key that uses the modifiers that are down.
    fn held_keys(&self, ui: &Ui) -> Vec<AnyElement> {
        let place = if self.pane == PaneId::List { Where::List } else { Where::Preview };
        let here = ui.keymap.all().filter(|(at, ..)| *at == place || *at == Where::Always);
        let mut keys = Vec::<(usize, Does)>::new();
        for (_, _, bound) in here.filter(|(_, chord, _)| ui.lit(chord)) {
            // Those of the app come first, in their order.
            let (order, does) = match bound {
                // The tabs show these themselves.
                Bound::Command(command) if Command::TABS.contains(command) => continue,
                Bound::Command(command) => (*command as usize, Does::Command(*command)),
                Bound::Action(id) => match self.actions.iter().find(|action| action.id == *id) {
                    Some(one) => (usize::MAX, Does::action(one.clone(), self.target.clone())),
                    None => continue,
                },
                Bound::Off => continue,
            };
            if !keys.iter().any(|(_, have)| *have == does) {
                keys.push((order, does));
            }
        }
        if keys.is_empty() {
            let none = div().text_color(ui.palette.muted).child("No keys with this");
            return vec![none.into_any_element()];
        }
        keys.sort_by_key(|(order, _)| *order);
        let keys = keys.into_iter();
        keys.map(|(_, does)| Button::of(does, Kind::Hint).into_any_element()).collect()
    }

    // --------------------------------------------------------------- above

    fn toast_layer(&self, ui: &Ui, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let note = self.toast.as_ref()?;
        let leads = match note.lead {
            Lead::Problem(_) => Some("Why"),
            Lead::Item(_) => Some("Show it"),
            Lead::Start(_) => Some("Go on"),
            Lead::Nowhere | Lead::Moved(..) => None,
        };
        let levels = match &note.lead {
            Lead::Moved(moved, item) => {
                let levels = self.host.levels(item).into_iter().enumerate();
                let level = |(at, (level, name)): (usize, (_, String))| {
                    let kind = if level == moved.level { Kind::Primary } else { Kind::Plain };
                    let id = format!("level-{at}");
                    Button::new(id, name.clone(), kind).on_click(
                        cx.listener(move |this, _, _, cx| this.move_for(&level, &name, cx)),
                    )
                };
                levels.map(level).collect()
            }
            _ => Vec::new(),
        };
        let card = toast(note.text.clone(), matches!(note.lead, Lead::Problem(_)), ui)
            .children(leads.map(|text| div().flex_none().bold().underline().child(text)))
            .children(levels)
            .on_click(cx.listener(|this, _, window, cx| this.read_toast(window, cx)));
        // Above the footer, also that of the settings.
        let settings = matches!(self.overlay, Some(Overlay::Settings(_)));
        let above = if settings { ui.size.footer + 1.4 } else { 0.9 };
        let layer = div().absolute().left_0().right_0().flex().justify_center();
        Some(layer.bottom(rems(ui.size.footer + above)).child(card))
    }

    fn above(&self, ui: &Ui, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = match self.overlay.as_ref()? {
            Overlay::Menu(menu) if menu.place.is_some() => {
                return Some(self.context_card(menu, ui, window, cx));
            }
            Overlay::Settings(page) => return Some(self.beside(page.clone(), ui)),
            Overlay::Menu(menu) => self.menu_card(menu, ui, cx),
            Overlay::Themes(at) => self.themes_card(*at, ui, cx),
            Overlay::Form(form) => self.form_card(form, ui, cx),
            Overlay::Confirm(jobs) => self.confirm_card(jobs, cx),
            Overlay::Progress(id) => self.progress_card(*id, ui, cx)?,
            Overlay::Problem(failure) => self.failure_card(failure, ui, cx),
            Overlay::Keys => self.keys_card(ui, cx),
            Overlay::Presets(presets) => self.presets_card(presets, ui, cx),
            Overlay::Record(name) => self.record_card(name, ui),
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
        let cover = div().absolute().bg(palette.canvas);
        div()
            .id("beside")
            .cover()
            .block_mouse_except_scroll()
            .on_click(|_, window, cx| Ui::run(&Command::Back.into(), window, cx))
            // Nothing of the preview peeks out around the card.
            .child(cover.top_0().right_0().bottom(rems(ui.size.footer)).left(list))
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
