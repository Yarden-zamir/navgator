//! Draw the navigator: a full-screen page of list, files and details.

use crate::readme::link_target;
use crate::{
    navigator::{CreateForm, DetailTab, Focus, Navigator, Overlay, Progress, TargetAction, FADE},
    theme::{dots, eyes, jaw, panel, tag_hue, Jaw, Palette, Shapes, MONO, TOOTH},
};
use gpui::{
    div, hsla, prelude::*, px, relative, rems, uniform_list, Animation, AnimationExt, AnyElement,
    App, Context, CursorStyle, Div, Entity, FontWeight, HighlightStyle, Hsla, MouseButton, Rems,
    SharedString, Stateful, StyledText, Window,
};
use gpui_component::{input::Input, text::TextView, tooltip::Tooltip};
use navgator::{
    content::GitSummary,
    create::filtered_create_indexes,
    engine::{EntryKind, GithubPage, Preview, ResultRow, StyledSegment, TextRun},
    model::{
        keybindings::{BindingContext, BindingTarget, CoreAction},
        AppTheme, SortMode,
    },
};
use std::sync::Arc;

const PROJECT_ICON: &str = "\u{f07b}";
const BRANCH_ICON: &str = "\u{e725}";
const REMOTE_ICON: &str = "\u{f0c2}";

pub const HEADER: Rems = Rems(3.3);
const FOOTER: Rems = Rems(2.5);
pub const TEETH: Rems = Rems(TOOTH);
/// From this width in rems, the details sit beside the files, not below them.
const WIDE: f32 = 105.;

/// The drag value of a line between two panels.
#[derive(Clone, Copy, PartialEq)]
enum Split {
    Columns,
    Rows,
}

struct Nothing;

impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

pub fn icon(glyph: impl Into<SharedString>) -> Div {
    div()
        .font_family(MONO)
        .w(rems(1.2))
        .flex_none()
        .flex()
        .justify_center()
        .child(glyph.into())
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

fn kbd(label: impl Into<SharedString>, palette: &Palette) -> Div {
    div()
        .font_family(MONO)
        .text_size(rems(0.68))
        .px(rems(0.35))
        .py(rems(0.05))
        .border(palette.edge())
        .border_color(palette.line)
        .bg(palette.surface)
        .text_color(palette.ink)
        .rounded(palette.corner(4.))
        .child(label.into())
}

pub fn button(id: impl Into<gpui::ElementId>, palette: &Palette) -> Stateful<Div> {
    let palette = *palette;
    let hover = move |style: gpui::StyleRefinement| match palette.theme {
        AppTheme::Quiet => style.bg(palette.raised).border_color(palette.muted),
        AppTheme::NeoBrutalism => style.shadow(palette.hard_shadow(3.)),
        AppTheme::Console => style
            .bg(palette.select)
            .text_color(palette.select_ink)
            .border_color(if palette.is_neo() {
                palette.line
            } else {
                palette.select
            }),
    };
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(rems(0.35))
        .px(rems(0.55))
        .py(rems(0.15))
        .text_size(rems(0.78))
        .text_color(palette.ink)
        .bg(palette.surface)
        .outlined(&palette)
        .when(palette.is_neo(), |button| {
            button.font_weight(FontWeight::BOLD)
        })
        .cursor(CursorStyle::PointingHand)
        .hover(hover)
        .active(move |style| {
            if palette.is_neo() {
                style.shadow(Vec::new())
            } else {
                style.opacity(0.75)
            }
        })
}

/// A tag in the hue it has in every front end: a soft chip, a sticker or a
/// bracketed word.
pub fn sticker(tag: &str, matched: bool, palette: &Palette) -> Div {
    let hue = tag_hue(tag);
    let chip = div()
        .flex()
        .items_center()
        .gap(rems(0.3))
        .text_size(rems(0.74));
    match palette.theme {
        AppTheme::Quiet => {}
        AppTheme::NeoBrutalism => {
            return chip
                .px(rems(0.4))
                .mr(px(2.))
                .mb(px(2.))
                .font_weight(palette.strong())
                .text_color(gpui::black())
                .bg(if matched {
                    hsla(52. / 360., 1., 0.65, 1.)
                } else {
                    hsla(hue, 0.95, 0.82, 1.)
                })
                .border(palette.edge())
                .border_color(palette.shadow)
                .rounded(palette.corner(4.))
                .shadow(palette.hard_shadow(2.))
                .child(tag.to_string());
        }
        AppTheme::Console => {
            let text = if palette.dark {
                hsla(hue, 0.6, 0.76, 1.)
            } else {
                hsla(hue, 0.7, 0.28, 1.)
            };
            return chip
                .text_color(text)
                .when(matched, |chip| chip.bg(palette.hit))
                .child(format!("[{tag}]"));
        }
    }
    let (fill, line, text) = if palette.dark {
        (
            hsla(hue, 0.3, 0.2, 1.),
            hsla(hue, 0.3, 0.38, 1.),
            hsla(hue, 0.45, 0.84, 1.),
        )
    } else {
        (
            hsla(hue, 0.45, 0.94, 1.),
            hsla(hue, 0.3, 0.78, 1.),
            hsla(hue, 0.55, 0.24, 1.),
        )
    };
    chip.px(rems(0.45))
        .text_color(text)
        .bg(fill)
        .border_1()
        .border_color(if matched { text } else { line })
        .rounded_full()
        .child(tag.to_string())
}

/// Split the leading icon off an entry name, and find where the repo name of
/// a worktree ends, so the branch can stand out.
fn name_parts(row: &ResultRow) -> (String, Vec<std::ops::Range<usize>>, usize) {
    let mut text = String::new();
    let mut hits = Vec::new();
    for TextRun { text: run, hit } in &row.display {
        let start = text.len();
        text.push_str(run);
        if *hit {
            hits.push(start..text.len());
        }
    }
    let skipped = text
        .char_indices()
        .find(|(_, ch)| ch.is_ascii_graphic() || ch.is_alphanumeric())
        .map_or(0, |(index, _)| index);
    let icon_only = text[..skipped].chars().all(|ch| {
        ch.is_whitespace() || ('\u{e000}'..='\u{f8ff}').contains(&ch) || ch as u32 > 0xf_0000
    });
    let skipped = if icon_only { skipped } else { 0 };
    let text = text.split_off(skipped);
    let hits = hits
        .into_iter()
        .filter(|hit| hit.end > skipped)
        .map(|hit| hit.start.saturating_sub(skipped)..hit.end - skipped)
        .collect();
    let repo = match row.kind {
        EntryKind::Project => 0,
        EntryKind::Worktree | EntryKind::RemoteBranch => {
            text.find(' ').map_or(0, |index| index + 1)
        }
    };
    (text, hits, repo)
}

/// The name of a row as the list shows it, without its icon.
pub fn row_name(row: &ResultRow) -> String {
    name_parts(row).0
}

/// Highlights for a name: the repo part quiet, matches on a green band.
fn name_highlights(
    hits: &[std::ops::Range<usize>],
    repo: usize,
    quiet: Hsla,
    hit: HighlightStyle,
) -> Vec<(std::ops::Range<usize>, HighlightStyle)> {
    let mut highlights = Vec::new();
    let mut cursor = 0;
    let mut push = |range: std::ops::Range<usize>, matched: bool| {
        // Split at the end of the repo part, because its style differs.
        let middle = repo.clamp(range.start, range.end);
        for (part, in_repo) in [(range.start..middle, true), (middle..range.end, false)] {
            if part.is_empty() {
                continue;
            }
            let mut style = if matched {
                hit
            } else {
                HighlightStyle::default()
            };
            if in_repo {
                style.font_weight = Some(FontWeight::NORMAL);
                if !matched {
                    style.color = Some(quiet);
                }
            }
            if style != HighlightStyle::default() {
                highlights.push((part, style));
            }
        }
    };
    for range in hits {
        push(cursor..range.start, false);
        push(range.clone(), true);
        cursor = range.end;
    }
    push(cursor..repo.max(cursor), false);
    highlights
}

/// The palette color for a segment that `erd` colored.
fn segment_color(value: &str, palette: &Palette) -> Hsla {
    let (saturation, lightness) = if palette.dark {
        (0.4, 0.72)
    } else {
        (0.45, 0.36)
    };
    let hue = |degrees: f32| hsla(degrees / 360., saturation, lightness, 1.);
    match value
        .strip_prefix("var(--ansi-")
        .and_then(|name| name.strip_suffix(')'))
        .map(|name| name.trim_start_matches("bright-"))
    {
        Some("red") => hue(355.),
        Some("green") => hue(140.),
        Some("yellow") => hue(38.),
        Some("blue") => hue(215.),
        Some("magenta") => hue(290.),
        Some("cyan") => hue(185.),
        Some(_) => palette.muted,
        None => gpui::Rgba::try_from(value).map_or(palette.ink, |color| {
            // `erd` picks these for a dark terminal; keep them readable.
            let mut color = Hsla::from(color);
            color.s = color.s.min(0.45);
            color.l = if palette.dark {
                color.l.max(0.6)
            } else {
                color.l.min(0.42)
            };
            color
        }),
    }
}

impl Render for Navigator {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = Palette::get(cx);
        let rem = px(crate::theme::font_size(&self.settings));
        window.set_rem_size(rem);
        let width = window.viewport_size().width;
        self.wide = width / rem >= WIDE;
        // Names stay readable with a large font on a small screen.
        let share = if self.wide {
            self.splits.wide_columns
        } else {
            self.splits.columns
        };
        self.list_width = (width * share).max(rem * 22.).min(width * 0.7);
        self.list_rems = self.list_width / rem;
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
            .track_focus(&self.root_focus)
            .on_any_mouse_down(cx.listener(|this, _, window, cx| this.keep_focus(window, cx)))
            .map(|page| match self.settings_view.clone() {
                Some(settings) => page.child(settings),
                None => page
                    .child(self.header(&palette, cx))
                    .child(self.body(&palette, cx))
                    .child(self.footer(&palette, cx)),
            })
            .children(self.overlay_layer(&palette, window, cx))
            .children(self.toast_layer(&palette, cx));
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

impl Navigator {
    // ------------------------------------------------------------- header

    fn header(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = palette.gator_ink;
        let rows = self.results.rows.len();
        let look = if rows > 1 {
            self.selected as f32 / (rows - 1) as f32
        } else {
            0.
        };
        let count = format!("{rows} / {}", self.results.total);
        div()
            .relative()
            .flex_none()
            .h(HEADER)
            .child(jaw(Jaw::Upper, *palette).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(TEETH)
                    .px(rems(1.))
                    .flex()
                    .items_center()
                    .gap(rems(0.75))
                    .text_color(ink)
                    .child(
                        eyes(*palette, look, self.busy())
                            .flex_none()
                            .h(rems(0.85))
                            .w(rems(1.9)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(rems(1.25))
                            .when(palette.is_neo(), |field| {
                                field
                                    .px(rems(0.6))
                                    .bg(palette.surface)
                                    .outlined(palette)
                                    .shadow(palette.hard_shadow(3.))
                            })
                            .flex()
                            .items_center()
                            .child(div().flex_1().min_w_0().child(plain_input(&self.search)))
                            .when(!self.query.is_empty(), |field| {
                                field.child(
                                    div()
                                        .id("clear-search")
                                        .flex_none()
                                        .px(rems(0.3))
                                        .text_color(palette.muted)
                                        .cursor(CursorStyle::PointingHand)
                                        .hover(|style| style.text_color(palette.ink))
                                        .child("×")
                                        .tooltip(tip(self
                                            .key_tip("Clear the search", CoreAction::ClearInput)))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.set_query(String::new(), window, cx);
                                            this.set_focus(Focus::Search, window, cx);
                                        })),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(MONO)
                            .text_size(rems(0.74))
                            .text_color(palette.muted)
                            .child(count),
                    )
                    .child(
                        self.chip(
                            "sort",
                            format!("\u{f0dc} {}", self.sort.label()),
                            false,
                            palette,
                        )
                        .tooltip(tip(self.key_tip("Sort order", CoreAction::CycleSort)))
                        .on_click(cx.listener(|this, _, window, cx| this.show_sort(window, cx))),
                    )
                    .child(
                        self.chip("remotes", "\u{f0c2} remotes", self.remotes, palette)
                            .tooltip(tip(self.key_tip(
                                "Remote branches of the selected repo",
                                CoreAction::ToggleRemotes,
                            )))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_remotes(cx))),
                    ),
            )
    }

    /// `text` with the key that does the same.
    fn key_tip(&self, text: &str, action: CoreAction) -> String {
        let target = BindingTarget::Core(action);
        let keymap = &self.settings.keymap;
        match keymap.first_chord_for_target(BindingContext::Navigator, &target) {
            Some(chord) => format!("{text} ({})", chord_label(chord)),
            None => text.to_string(),
        }
    }

    fn chip(
        &self,
        id: &'static str,
        label: impl Into<SharedString>,
        on: bool,
        palette: &Palette,
    ) -> Stateful<Div> {
        button(id, palette)
            .flex_none()
            .font_family(MONO)
            .when(on, |chip| {
                chip.bg(palette.select).text_color(palette.select_ink)
            })
            .child(label.into())
    }

    // --------------------------------------------------------------- body

    fn body(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let details = self.detail_tabs();
        let has_details = !details.is_empty() || self.details_pending();
        div()
            .id("body")
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .on_drag_move::<Split>(cx.listener(
                |this, event: &gpui::DragMoveEvent<Split>, _, cx| {
                    let (split, bounds, at) = (*event.drag(cx), event.bounds, event.event.position);
                    match split {
                        Split::Columns => {
                            let share = (at.x - bounds.left()) / bounds.size.width;
                            if this.wide {
                                this.splits.wide_columns = share.clamp(0.1, 0.7);
                            } else {
                                this.splits.columns = share.clamp(0.2, 0.7);
                            }
                        }
                        Split::Rows if this.wide => {
                            let left = bounds.left() + this.list_width;
                            let share = (at.x - left) / (bounds.right() - left);
                            this.splits.wide_rows = share.clamp(0.15, 0.85);
                        }
                        Split::Rows => {
                            let share = (at.y - bounds.top()) / bounds.size.height;
                            this.splits.rows = share.clamp(0.15, 0.85);
                        }
                    }
                    cx.notify();
                },
            ))
            .on_drop::<Split>(cx.listener(|this, _, _, _| this.splits.save()))
            .child(
                div()
                    .h_full()
                    .w(self.list_width)
                    .flex_none()
                    .min_w_0()
                    .child(panel(palette, self.rows(palette, cx))),
            )
            .child(self.split_line(Split::Columns, palette, cx))
            .child(
                div()
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .when(!self.wide, |side| side.flex_col())
                    .child(
                        div()
                            .min_h_0()
                            .min_w_0()
                            .map(|files| {
                                if !has_details {
                                    files.flex_1()
                                } else if self.wide {
                                    files
                                        .flex_none()
                                        .h_full()
                                        .w(relative(self.splits.wide_rows))
                                } else {
                                    files.flex_none().w_full().h(relative(self.splits.rows))
                                }
                            })
                            .child(panel(palette, self.preview_panel(palette, cx))),
                    )
                    .when(has_details, |side| {
                        side.child(self.split_line(Split::Rows, palette, cx)).child(
                            div()
                                .flex_1()
                                .min_h_0()
                                .min_w_0()
                                .child(panel(palette, self.detail_panel(&details, palette, cx))),
                        )
                    }),
            )
    }

    fn split_line(
        &self,
        split: Split,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let vertical = split == Split::Columns || self.wide;
        // A thin line with a wider area to grab.
        let grab = div()
            .absolute()
            .id(match split {
                Split::Columns => "split-columns",
                Split::Rows => "split-rows",
            })
            .map(|grab| {
                if vertical {
                    grab.top_0()
                        .bottom_0()
                        .left(px(-4.))
                        .w(px(9.))
                        .cursor(CursorStyle::ResizeLeftRight)
                } else {
                    grab.left_0()
                        .right_0()
                        .top(px(-4.))
                        .h(px(9.))
                        .cursor(CursorStyle::ResizeUpDown)
                }
            })
            .on_drag(split, |_, _, _, cx| cx.new(|_| Nothing))
            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    let initial = crate::platform::Splits::default();
                    match split {
                        Split::Columns if this.wide => {
                            this.splits.wide_columns = initial.wide_columns;
                        }
                        Split::Columns => this.splits.columns = initial.columns,
                        Split::Rows if this.wide => this.splits.wide_rows = initial.wide_rows,
                        Split::Rows => this.splits.rows = initial.rows,
                    }
                    this.splits.save();
                    cx.notify();
                }
            }));
        div()
            .relative()
            .flex_none()
            // The gap between two cards needs no line.
            .when(!palette.is_neo(), |line| line.bg(palette.hairline))
            .map(|line| {
                let width = px(if palette.is_neo() { 0. } else { 1. });
                if vertical {
                    line.h_full().w(width)
                } else {
                    line.w_full().h(width)
                }
            })
            .child(grab)
    }

    fn rows(&self, palette: &Palette, cx: &mut Context<Self>) -> AnyElement {
        if self.results.rows.is_empty() {
            let text = if self.query.is_empty() {
                "No results".to_string()
            } else {
                format!("Nothing matches \"{}\"", self.query)
            };
            return div()
                .p(rems(1.2))
                .text_color(palette.muted)
                .child(text)
                .into_any_element();
        }
        let palette = *palette;
        uniform_list(
            "rows",
            self.results.rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|index| this.render_row(index, &palette, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.list_scroll)
        .size_full()
        .into_any_element()
    }

    fn render_row(&self, index: usize, palette: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let row = &self.results.rows[index];
        let today = self.today.clone();
        let selected = index == self.selected;
        let (ink, quiet) = if selected {
            (palette.select_ink, palette.select_ink.opacity(0.78))
        } else {
            (palette.ink, palette.muted)
        };
        let hit = HighlightStyle {
            background_color: Some(if selected {
                palette.accent.opacity(0.28)
            } else {
                palette.hit
            }),
            ..Default::default()
        };
        let (text, hits, repo) = name_parts(row);
        let highlights = name_highlights(&hits, repo, quiet, hit);
        let glyph = match row.kind {
            EntryKind::Project => PROJECT_ICON,
            EntryKind::Worktree => BRANCH_ICON,
            EntryKind::RemoteBranch => REMOTE_ICON,
        };
        let mut tags = row.tags.iter().collect::<Vec<_>>();
        tags.sort_by_key(|tag| !tag.matched);
        // A narrow list needs its room for the names.
        let room = match self.list_rems {
            width if width < 25. => 0,
            width if width < 31. => 1,
            _ => 2,
        };
        tags.truncate(room.max(usize::from(tags.first().is_some_and(|tag| tag.matched))));

        div()
            .id(("row", index))
            .group("row")
            .w_full()
            .h(rems(1.95))
            .flex()
            .items_center()
            .gap(rems(0.5))
            .pl(rems(0.55))
            .pr(rems(0.8))
            .border_l(palette.row_edge())
            .border_color(gpui::transparent_black())
            .text_color(ink)
            .when(palette.is_neo(), |item| item.pl(rems(0.35)))
            .when(palette.is_neo() && selected, |item| {
                item.font_weight(FontWeight::BOLD)
            })
            .cursor(CursorStyle::PointingHand)
            .map(|item| {
                if selected {
                    item.bg(palette.select)
                        .border_color(if self.focus == Focus::Search {
                            palette.accent
                        } else {
                            palette.line
                        })
                } else {
                    item.when(index % 2 == 1, |item| item.bg(palette.stripe))
                        .hover(|style| style.bg(palette.raised))
                }
            })
            .child(icon(glyph).text_color(quiet))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .id(("name", index))
                    .tooltip(tip(row.metadata_path.clone()))
                    .child(StyledText::new(text).with_highlights(highlights)),
            )
            .children(row.context.clone().map(|context| {
                div()
                    .max_w(relative(0.4))
                    .truncate()
                    .text_size(rems(0.72))
                    .text_color(quiet)
                    .child(context)
            }))
            .when(row.context.is_none(), |item| {
                // A dot keeps the tag color without a loud chip per row.
                item.children(tags.into_iter().map(|tag| {
                    let name = tag.name.clone();
                    div()
                        .id(SharedString::from(format!("row-{index}-{name}")))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(rems(0.25))
                        .text_size(rems(0.72))
                        .text_color(if tag.matched { ink } else { quiet })
                        .child(div().size(rems(0.4)).rounded_full().bg(hsla(
                            tag_hue(&tag.name),
                            0.4,
                            0.58,
                            1.,
                        )))
                        .child(short_tag(&tag.name))
                        .tooltip(tip(format!("Filter by #{name}")))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.filter_by_tag(&name, window, cx);
                        }))
                }))
            })
            .child(
                div()
                    .flex_none()
                    .w(rems(3.6))
                    .whitespace_nowrap()
                    .text_right()
                    .font_family(MONO)
                    .text_size(rems(0.7))
                    .text_color(quiet)
                    .child(
                        row.date
                            .as_deref()
                            .map(|date| short_date(date, &today))
                            .unwrap_or_default(),
                    ),
            )
            .child(
                div()
                    .id(("more", index))
                    .flex_none()
                    .font_family(MONO)
                    .invisible()
                    .group_hover("row", |style| style.visible())
                    .child("\u{f141}")
                    .tooltip(tip("Actions (or right-click the row)"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.set_focus(Focus::Search, window, cx);
                        this.start_target(TargetAction::Picker, Some(index), window, cx);
                    })),
            )
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    this.set_focus(Focus::Search, window, cx);
                    if event.click_count() == 2 {
                        this.start_target(TargetAction::Primary, Some(index), window, cx);
                    } else {
                        this.select(index, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, window, cx| {
                    this.set_focus(Focus::Search, window, cx);
                    this.start_target(TargetAction::Picker, Some(index), window, cx);
                }),
            )
            .into_any_element()
    }

    // ------------------------------------------------------------ preview

    fn panel_marker(&self, on: bool, palette: &Palette) -> impl IntoElement {
        div()
            .size(rems(0.4))
            .flex_none()
            .rounded(palette.corner(99.))
            .bg(if on { palette.accent } else { palette.hairline })
    }

    fn preview_panel(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = matches!(self.focus, Focus::Preview | Focus::TagEdit);
        let preview = self.preview();
        let root = match preview.as_deref() {
            Some(Preview::Local(local)) => Some(local.root_path.clone()),
            _ => self.row().map(|row| row.metadata_path.clone()),
        };
        let mut title = root
            .as_deref()
            .map_or("Preview", |root| {
                root.rsplit('/')
                    .next()
                    .filter(|name| !name.is_empty())
                    .unwrap_or(root)
            })
            .to_string();
        if !self.worktree_filter.is_empty() {
            title = format!("{title} / {}", self.worktree_filter);
        }
        let url = self
            .page()
            .and_then(|page| page.as_ref().as_ref().and_then(|page| page.url.clone()));
        let tabs = self.visible_tabs();

        div()
            .id("preview")
            .size_full()
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.focus != Focus::TagEdit {
                        this.set_focus(Focus::Preview, window, cx);
                    }
                }),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.5))
                    .px(rems(0.9))
                    .pt(rems(0.55))
                    .pb(rems(0.45))
                    .child(self.panel_marker(focused, palette))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(rems(1.05))
                            .font_weight(palette.strong())
                            .child(title),
                    )
                    .when(self.row().is_some(), |header| {
                        header
                            .child(
                                button("copy-path", palette)
                                    .child(icon("\u{f0c5}"))
                                    .tooltip(tip("Copy the path"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.copy_path(window, cx);
                                    })),
                            )
                            .children(url.map(|url| {
                                button("github", palette)
                                    .child(icon("\u{f09b}"))
                                    .tooltip(tip(url.clone()))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        cx.open_url(&url);
                                    })
                            }))
                            .child(
                                button("actions", palette)
                                    .child(icon("\u{f0e7}"))
                                    .child("Actions")
                                    .tooltip(tip("Actions for this path"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.start_target(TargetAction::Picker, None, window, cx);
                                    })),
                            )
                    }),
            )
            .when(tabs.len() > 1, |panel| {
                let active = self.tab.min(tabs.len() - 1);
                panel.child(tab_strip(
                    "worktrees",
                    tabs.iter()
                        .map(|tab| (tab.label.clone(), Some(tab.path.clone())))
                        .collect(),
                    active,
                    Some(&self.tab_scroll),
                    palette,
                    cx.listener(|this, index: &usize, _, cx| this.select_tab(*index, cx)),
                ))
            })
            .child(
                div()
                    .id("preview-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.preview_scroll)
                    .px(rems(0.9))
                    .pb(rems(0.8))
                    .child(self.tag_line(palette, cx))
                    .child(self.preview_body(preview, palette)),
            )
    }

    fn preview_body(&self, preview: Option<Arc<Preview>>, palette: &Palette) -> AnyElement {
        let quiet = |text: &'static str| {
            div()
                .py(rems(0.3))
                .text_color(palette.muted)
                .child(text)
                .into_any_element()
        };
        if self.row().is_none() {
            return quiet("No selection");
        }
        let Some(preview) = preview else {
            return quiet("Loading preview...");
        };
        match &*preview {
            Preview::Remote(remote) => div()
                .child(section(
                    "Remote branch",
                    std::slice::from_ref(&remote.remote_branch),
                    palette,
                ))
                .child(section(
                    "Target worktree",
                    std::slice::from_ref(&remote.target_display),
                    palette,
                ))
                .child(match &remote.recent_commits {
                    Some(commits) => section("Recent commits", commits, palette),
                    None => quiet("No git summary available"),
                })
                .into_any_element(),
            Preview::Local(_) => {
                let Some(tree) = self.tree() else {
                    return quiet("Loading preview...");
                };
                let body = match (&tree.lines, tree.is_dir) {
                    (_, false) => quiet("Not a directory"),
                    (None, true) => quiet("erd output not available"),
                    (Some(lines), true) => tree_lines(lines, palette),
                };
                div()
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(rems(0.76))
                            .text_color(palette.muted)
                            .pb(rems(0.3))
                            .child(tree.display_path.clone()),
                    )
                    .child(body)
                    .into_any_element()
            }
        }
    }

    fn tag_line(&self, palette: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let line = || {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(rems(0.35))
                .pb(rems(0.4))
        };
        let Some(edit) = &self.tag_edit else {
            let Some(row) = self.row() else {
                return div().into_any_element();
            };
            let empty = row.tags.is_empty();
            return line()
                .children(row.tags.iter().map(|tag| {
                    let name = tag.name.clone();
                    let on = self
                        .query
                        .split_whitespace()
                        .any(|word| word.strip_prefix('#') == Some(name.as_str()));
                    sticker(&name, on, palette)
                        .id(SharedString::from(format!("tag-{name}")))
                        .cursor(CursorStyle::PointingHand)
                        .tooltip(tip(if on {
                            format!("Stop filtering by #{name}")
                        } else {
                            format!("Filter by #{name}")
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.filter_by_tag(&name, window, cx);
                        }))
                }))
                .child(
                    div()
                        .id("edit-tags")
                        .text_size(rems(0.74))
                        .text_color(palette.muted)
                        .cursor(CursorStyle::PointingHand)
                        .hover(|style| style.text_color(palette.ink))
                        .child(if empty { "+ Add tags" } else { "Edit tags" })
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.edit_tags(window, cx);
                        })),
                )
                .into_any_element();
        };
        let suggestions = self.tag_suggestions(cx);
        div()
            .child(
                line()
                    .children(edit.tags.iter().map(|tag| {
                        let name = tag.clone();
                        sticker(tag, false, palette)
                            .child("×")
                            .id(SharedString::from(format!("remove-{name}")))
                            .cursor(CursorStyle::PointingHand)
                            .tooltip(tip(format!("Remove {name}")))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_tag(&name, cx);
                            }))
                    }))
                    .child(
                        div()
                            .w(rems(11.))
                            .px(rems(0.4))
                            .outlined(palette)
                            .border_color(palette.accent)
                            .text_size(rems(0.85))
                            .child(plain_input(&edit.input)),
                    )
                    .child(
                        button("save-tags", palette)
                            .bg(palette.accent)
                            .text_color(palette.accent_ink)
                            .child("Save")
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.save_tags(window, cx);
                            })),
                    )
                    .child(
                        button("cancel-tags", palette)
                            .child("Cancel")
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tags(window, cx);
                            })),
                    ),
            )
            .child(line().children(suggestions.into_iter().take(24).map(|tag| {
                sticker(&tag, false, palette)
                    .id(SharedString::from(format!("add-{tag}")))
                    .opacity(0.8)
                    .hover(|style| style.opacity(1.))
                    .cursor(CursorStyle::PointingHand)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.add_tag(tag.clone(), window, cx);
                    }))
            })))
            .into_any_element()
    }

    // ------------------------------------------------------------- detail

    fn detail_panel(
        &self,
        tabs: &[DetailTab],
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.detail_index();
        let content = tabs.get(active).and_then(|tab| match tab {
            DetailTab::Github => self.page().and_then(|page| {
                page.as_ref()
                    .as_ref()
                    .map(|page| github_body(page, palette))
            }),
            DetailTab::Git => self
                .git()
                .and_then(|git| git.as_ref().as_ref().map(|git| git_body(git, palette))),
        });
        div()
            .id("detail")
            .size_full()
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.set_focus(Focus::Detail, window, cx)),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .pl(rems(0.9))
                    .pt(rems(0.45))
                    .child(
                        div()
                            .pb(rems(0.45))
                            .child(self.panel_marker(self.focus == Focus::Detail, palette)),
                    )
                    .child(tab_strip(
                        "details",
                        tabs.iter()
                            .map(|tab| {
                                let label = match tab {
                                    DetailTab::Github => "GitHub",
                                    DetailTab::Git => "Git",
                                };
                                (label.to_string(), None)
                            })
                            .collect(),
                        active,
                        None,
                        palette,
                        cx.listener(|this, index: &usize, _, cx| this.select_detail(*index, cx)),
                    )),
            )
            .child(
                div()
                    .id("detail-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.detail_scroll)
                    .px(rems(0.9))
                    .pt(rems(0.3))
                    .pb(rems(0.8))
                    .children(content),
            )
    }

    // ------------------------------------------------------------- footer

    /// The key and name of the first binding of `action`, as a button.
    fn hint(
        &self,
        action: CoreAction,
        text: impl Into<SharedString>,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let context = self.context();
        let chord = self
            .settings
            .keymap
            .first_chord_for_target(context, &BindingTarget::Core(action))?;
        Some(
            div()
                .id(SharedString::from(format!("hint-{}", action.as_str())))
                .flex()
                .items_center()
                .gap(rems(0.3))
                .cursor(CursorStyle::PointingHand)
                .child(kbd(chord_label(chord), palette))
                .child(text.into())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.click_hint(action, window, cx);
                }))
                .into_any_element(),
        )
    }

    fn click_hint(&mut self, action: CoreAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            CoreAction::Navigate => self.start_target(TargetAction::Primary, None, window, cx),
            CoreAction::Actions => self.start_target(TargetAction::Picker, None, window, cx),
            CoreAction::Create => self.open_create(window, cx),
            CoreAction::CopyPath => self.copy_path(window, cx),
            CoreAction::DeleteWorktree => self.delete_worktree(window, cx),
            CoreAction::ToggleRemotes => self.toggle_remotes(cx),
            CoreAction::EditTags => self.edit_tags(window, cx),
            CoreAction::CycleSort => self.set_sort(self.sort.next(), cx),
            CoreAction::MoveRight => self.set_focus(Focus::Preview, window, cx),
            CoreAction::MoveLeft => self.set_focus(Focus::Search, window, cx),
            CoreAction::Confirm => self.save_tags(window, cx),
            CoreAction::Accept => self.commit_tag_input(window, cx),
            CoreAction::RemoveLastTag => self.remove_last_tag(cx),
            CoreAction::Cancel => self.close_tags(window, cx),
            _ => {}
        }
    }

    fn footer(&self, palette: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let worktree = self
            .row()
            .is_some_and(|row| matches!(row.kind, EntryKind::Worktree));
        let primary = self.primary.clone().unwrap_or_else(|| "open".to_string());
        let hints = if self.overlay.is_some() {
            Vec::new()
        } else if self.focus == Focus::TagEdit {
            vec![
                self.hint(CoreAction::Confirm, "save", palette, cx),
                self.hint(CoreAction::Accept, "add tag", palette, cx),
                self.hint(CoreAction::RemoveLastTag, "remove last", palette, cx),
                self.hint(CoreAction::Cancel, "cancel", palette, cx),
            ]
        } else {
            vec![
                self.hint(CoreAction::Navigate, primary, palette, cx),
                self.hint(CoreAction::Actions, "actions", palette, cx),
                self.hint(CoreAction::Create, "create", palette, cx),
                self.hint(CoreAction::CopyPath, "copy path", palette, cx),
                self.hint(CoreAction::EditTags, "tags", palette, cx),
                worktree
                    .then(|| self.hint(CoreAction::DeleteWorktree, "delete worktree", palette, cx))
                    .flatten(),
                if self.focus == Focus::Search {
                    self.hint(CoreAction::MoveRight, "preview", palette, cx)
                } else {
                    self.hint(CoreAction::MoveLeft, "back", palette, cx)
                },
            ]
        };
        let remote = self.remotes.then(|| {
            let failed = self.remote_note.is_some() || self.results.remote.error;
            let text = self
                .remote_note
                .clone()
                .or_else(|| self.results.remote.message.clone())?;
            Some(
                div()
                    .id("remote-note")
                    .tooltip(tip(text.clone()))
                    .max_w(rems(18.))
                    .truncate()
                    .px(rems(0.4))
                    .when(failed, |note| {
                        note.bg(palette.error).text_color(palette.error_ink)
                    })
                    .child(text),
            )
        });
        div()
            .relative()
            .flex_none()
            .h(FOOTER)
            .child(jaw(Jaw::Lower, *palette).absolute().inset_0())
            .child(
                div()
                    .absolute()
                    .top(TEETH)
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .px(rems(1.))
                    .flex()
                    .items_center()
                    .gap(rems(0.9))
                    .text_size(rems(0.78))
                    .text_color(palette.gator_ink)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(rems(1.4))
                            .overflow_hidden()
                            .flex()
                            .flex_wrap()
                            .gap(rems(0.9))
                            .children(hints.into_iter().flatten()),
                    )
                    .children(remote.flatten())
                    .child(
                        button("themes", palette)
                            .child(icon("\u{f1fc}"))
                            .tooltip(tip("Themes (⌘T)"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.show_themes(window, cx)),
                            ),
                    )
                    .child(
                        button("keys", palette)
                            .child(icon("\u{f11c}"))
                            .tooltip(tip("All key bindings (F1)"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.show_keys(window, cx)),
                            ),
                    )
                    .child(
                        button("settings", palette)
                            .child(icon("\u{f013}"))
                            .tooltip(tip("Settings (⌘,)"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.open_settings(window, cx)),
                            ),
                    ),
            )
    }

    fn toast_layer(&self, palette: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let toast = self.toast.as_ref()?;
        let (fill, ink) = if toast.error {
            (palette.error, palette.error_ink)
        } else {
            (palette.surface, palette.ink)
        };
        Some(
            div()
                .absolute()
                .bottom(rems(3.8))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("toast")
                        .card(palette)
                        .bg(fill)
                        .text_color(ink)
                        .max_w(relative(0.8))
                        .px(rems(0.8))
                        .py(rems(0.35))
                        .flex()
                        .items_center()
                        .gap(rems(0.5))
                        .text_size(rems(0.85))
                        .child(icon(if toast.error { "\u{f071}" } else { "\u{f00c}" }))
                        .child(toast.text.clone())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toast = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    // ----------------------------------------------------------- overlays

    fn overlay_layer(
        &self,
        palette: &Palette,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = match self.overlay.as_ref()? {
            // Nothing shows yet, but a click must not start something else.
            Overlay::Progress(progress) if !progress.visible => {
                return Some(div().absolute().inset_0().occlude().into_any_element());
            }
            Overlay::Progress(progress) => self.progress_card(progress, palette, cx),
            Overlay::Actions {
                settings,
                path,
                query,
                selected,
                visible,
            } => {
                let items = &settings.actions.items;
                let rows = visible
                    .iter()
                    .map(|&index| (items[index].icon.clone(), items[index].label.clone()))
                    .collect();
                let definitions = visible
                    .iter()
                    .map(|&index| items[index].clone())
                    .collect::<Vec<_>>();
                let from = navgator::content::display_path_for_user(path);
                let path = path.clone();
                let pick = cx.listener(move |this, index: &usize, window, cx| {
                    let action = definitions[*index].clone();
                    this.run_action(action, path.clone(), window, cx);
                });
                self.picker_card(
                    "Actions",
                    from,
                    Some(query),
                    rows,
                    *selected,
                    "No actions for this path",
                    (CoreAction::Run, "run"),
                    palette,
                    cx,
                    pick,
                )
            }
            Overlay::CreatePicker {
                settings,
                path,
                query,
                selected,
            } => {
                let items = &settings.create.items;
                let visible = filtered_create_indexes(items, query);
                let rows = visible
                    .iter()
                    .map(|&index| (items[index].icon.clone(), items[index].label.clone()))
                    .collect();
                let recipes = visible
                    .iter()
                    .map(|&index| (index, items[index].clone()))
                    .collect::<Vec<_>>();
                let path = path.clone();
                let from = path
                    .as_deref()
                    .map(navgator::content::display_path_for_user)
                    .unwrap_or_default();
                let pick = cx.listener(move |this, index: &usize, window, cx| {
                    let (index, item) = recipes[*index].clone();
                    this.open_create_form(index, item, path.clone(), window, cx);
                });
                self.picker_card(
                    "Create",
                    from,
                    Some(query),
                    rows,
                    *selected,
                    "No create recipes match",
                    (CoreAction::Confirm, "choose"),
                    palette,
                    cx,
                    pick,
                )
            }
            Overlay::CreateForm(form) => self.create_card(form, palette, cx),
            Overlay::Keys => self.keys_card(palette, cx),
            Overlay::Themes(selected) => self.themes_card(*selected, palette, cx),
            Overlay::Sort(selected) => {
                let rows = SortMode::ALL
                    .iter()
                    .map(|mode| {
                        let mark = (*mode == self.sort).then(|| "\u{f00c}".to_string());
                        (mark, sort_name(*mode).to_string())
                    })
                    .collect();
                let pick = cx.listener(|this, index: &usize, window, cx| {
                    this.choose_sort(SortMode::ALL[*index], window, cx);
                });
                self.picker_card(
                    "Sort",
                    String::new(),
                    None,
                    rows,
                    *selected,
                    "",
                    (CoreAction::Confirm, "sort"),
                    palette,
                    cx,
                    pick,
                )
            }
        };
        Some(
            div()
                .id("scrim")
                .absolute()
                .inset_0()
                .occlude()
                .bg(gpui::black().opacity(if palette.dark { 0.4 } else { 0.18 }))
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(|this, _, window, cx| this.close_overlay(window, cx)))
                .child(card)
                .into_any_element(),
        )
    }

    /// A card on the scrim. Clicks inside it do not close it.
    fn dialog(
        &self,
        palette: &Palette,
        width: f32,
        title: &str,
        note: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let closable = !matches!(&self.overlay, Some(Overlay::Progress(progress)) if progress.error.is_none() && !progress.detachable);
        let failed =
            matches!(&self.overlay, Some(Overlay::Progress(progress)) if progress.error.is_some());
        let (fill, ink) = if failed {
            (palette.error, palette.error_ink)
        } else {
            (palette.gator, palette.gator_ink)
        };
        div()
            .id("dialog")
            .card(palette)
            .w(rems(width))
            .max_w(relative(0.9))
            .max_h(relative(0.84))
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_click(|_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.6))
                    .px(rems(0.9))
                    .py(rems(0.4))
                    // Inside the border of the card.
                    .rounded_t(palette.corner(9.) * if palette.is_neo() { 0.5 } else { 1. })
                    .bg(fill)
                    .text_color(ink)
                    .border_b_1()
                    .border_color(palette.hairline)
                    .child(
                        div()
                            .flex_none()
                            .font_weight(palette.strong())
                            .child(title.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO)
                            .text_size(rems(0.72))
                            .child(note),
                    )
                    .when(closable, |bar| {
                        bar.child(
                            div()
                                .id("close-dialog")
                                .flex_none()
                                .px(rems(0.3))
                                .cursor(CursorStyle::PointingHand)
                                .opacity(0.7)
                                .hover(|style| style.opacity(1.))
                                .child("×")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_overlay(window, cx)
                                })),
                        )
                    }),
            )
    }

    /// The keys that work in the open dialog.
    fn dialog_keys(&self, keys: &[(CoreAction, &'static str)], palette: &Palette) -> Div {
        self.key_row(keys, palette)
            .flex_none()
            .px(rems(0.9))
            .py(rems(0.4))
            .border_t_1()
            .border_color(palette.hairline)
    }

    fn key_row(&self, keys: &[(CoreAction, &'static str)], palette: &Palette) -> Div {
        let context = self.context();
        div()
            .flex()
            .flex_wrap()
            .gap(rems(0.9))
            .text_size(rems(0.74))
            .text_color(palette.muted)
            .children(keys.iter().filter_map(|&(action, text)| {
                let chord = self
                    .settings
                    .keymap
                    .first_chord_for_target(context, &BindingTarget::Core(action))?;
                Some(
                    div()
                        .flex()
                        .items_center()
                        .gap(rems(0.3))
                        .child(kbd(chord_label(chord), palette))
                        .child(text),
                )
            }))
    }

    #[allow(clippy::too_many_arguments)]
    fn picker_card(
        &self,
        title: &str,
        note: String,
        // `None` for a short list that needs no filter.
        query: Option<&str>,
        rows: Vec<(Option<String>, String)>,
        selected: usize,
        empty: &'static str,
        confirm: (CoreAction, &'static str),
        palette: &Palette,
        cx: &mut Context<Self>,
        pick: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let pick = std::rc::Rc::new(pick);
        self.dialog(palette, 30., title, note, cx)
            .children(query.map(|query| {
                div()
                    .flex_none()
                    .px(rems(0.9))
                    .py(rems(0.4))
                    .border_b_1()
                    .border_color(palette.hairline)
                    .map(|line| {
                        if query.is_empty() {
                            line.text_color(palette.muted).child("Type to filter")
                        } else {
                            line.font_weight(FontWeight::BOLD)
                                .child(format!("{query}▏"))
                        }
                    })
            }))
            .child(
                div()
                    .id("picker")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.picker_scroll)
                    .py(rems(0.3))
                    .when(rows.is_empty(), |list| {
                        list.child(
                            div()
                                .px(rems(0.9))
                                .py(rems(0.4))
                                .text_color(palette.muted)
                                .child(empty),
                        )
                    })
                    .children(rows.into_iter().enumerate().map(|(index, (glyph, label))| {
                        let pick = pick.clone();
                        picker_row(index, index == selected, palette)
                            .child(icon(glyph.unwrap_or_default()))
                            .child(label)
                            .on_click(move |_, window, cx| pick(&index, window, cx))
                    })),
            )
            .child(self.dialog_keys(
                &[
                    confirm,
                    (CoreAction::MoveUp, "up"),
                    (CoreAction::MoveDown, "down"),
                    (CoreAction::Cancel, "close"),
                ],
                palette,
            ))
            .into_any_element()
    }

    fn create_card(
        &self,
        form: &CreateForm,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item = &form.item;
        let from = form
            .path
            .as_deref()
            .map(navgator::content::display_path_for_user)
            .unwrap_or_default();
        self.dialog(palette, 38., &item.label, from, cx)
            .child(
                div()
                    .id("prompts")
                    .flex_shrink(1.)
                    .min_h(rems(4.))
                    .overflow_y_scroll()
                    .p(rems(0.9))
                    .flex()
                    .flex_col()
                    .gap(rems(0.6))
                    .children(item.prompts.iter().zip(&form.inputs).enumerate().map(
                        |(index, (prompt, input))| {
                            let active = index == form.active;
                            div()
                                .flex()
                                .flex_col()
                                .gap(rems(0.15))
                                .child(div().label(palette).child(format!(
                                    "{}{}",
                                    prompt.label,
                                    if prompt.required { " *" } else { "" }
                                )))
                                .child(
                                    div()
                                        .px(rems(0.5))
                                        .py(rems(0.2))
                                        .bg(palette.surface)
                                        .outlined(palette)
                                        .when(active, |field| field.border_color(palette.accent))
                                        .child(plain_input(input)),
                                )
                        },
                    ))
                    .children(form.error.clone().map(|error| {
                        div()
                            .px(rems(0.5))
                            .bg(palette.error)
                            .text_color(palette.error_ink)
                            .child(error)
                    })),
            )
            .when(!form.suggestions.is_empty(), |card| {
                card.child(
                    div()
                        .id("completions")
                        .flex_shrink(1.)
                        .min_h(rems(4.))
                        .max_h(rems(11.))
                        .overflow_y_scroll()
                        .track_scroll(&self.completion_scroll)
                        .border_t_1()
                        .border_color(palette.hairline)
                        .py(rems(0.3))
                        .children(form.suggestions.iter().enumerate().map(|(index, path)| {
                            let on = form.completions && index == form.suggestion;
                            picker_row(index, on, palette)
                                .font_family(MONO)
                                .text_size(rems(0.8))
                                .child(icon(if path.is_dir { "\u{f07b}" } else { "\u{f15b}" }))
                                .child(path.display.clone())
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.accept_suggestion(index, window, cx);
                                }))
                        })),
                )
            })
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(rems(0.6))
                    .px(rems(0.9))
                    .py(rems(0.5))
                    .border_t_1()
                    .border_color(palette.hairline)
                    .child(
                        self.key_row(
                            match (form.completions, form.suggestions.is_empty()) {
                                (true, _) => &[
                                    (CoreAction::Accept, "take it"),
                                    (CoreAction::MoveDown, "next"),
                                    (CoreAction::MoveLeft, "back to the text"),
                                ],
                                (false, false) => &[
                                    (CoreAction::MoveRight, "suggestions"),
                                    (CoreAction::Accept, "take the first"),
                                    (CoreAction::Back, "back"),
                                ],
                                (false, true) => &[
                                    (CoreAction::Confirm, "create"),
                                    (CoreAction::MoveDown, "next field"),
                                    (CoreAction::Back, "back"),
                                ],
                            },
                            palette,
                        )
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(button("close-form", palette).child("Close").on_click(
                        cx.listener(|this, _, window, cx| this.close_overlay(window, cx)),
                    ))
                    .child(
                        button("submit-form", palette)
                            .bg(palette.accent)
                            .text_color(palette.accent_ink)
                            .child("Create")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.submit_create(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn progress_card(
        &self,
        progress: &Progress,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let failed = progress.error.is_some();
        let note = match (failed, progress.detachable) {
            (true, _) => "failed, Esc closes",
            (false, true) => "running, Esc lets it go on",
            (false, false) => "running",
        };
        let last = progress.messages.len().saturating_sub(12);
        self.dialog(palette, 36., &progress.title, note.to_string(), cx)
            .child(
                div()
                    .id("progress")
                    .overflow_y_scroll()
                    .track_scroll(&self.overlay_scroll)
                    .p(rems(0.9))
                    .flex()
                    .flex_col()
                    .gap(rems(0.3))
                    .font_family(MONO)
                    .text_size(rems(0.8))
                    .children(
                        progress.messages[last..]
                            .iter()
                            .map(|message| div().text_color(palette.muted).child(message.clone())),
                    )
                    .children(progress.error.clone().map(|error| {
                        div()
                            .p(rems(0.5))
                            .bg(palette.error)
                            .text_color(palette.error_ink)
                            .child(error)
                    })),
            )
            .when(failed, |card| {
                card.child(
                    div().flex_none().flex().justify_end().p(rems(0.5)).child(
                        button("copy-error", palette)
                            .child("Copy error")
                            .tooltip(tip("⌘C"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.copy_error(window, cx)),
                            ),
                    ),
                )
            })
            .into_any_element()
    }

    /// Every theme, drawn in its own colors and shapes. The page behind
    /// shows the selected one.
    fn themes_card(
        &self,
        selected: usize,
        palette: &Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tiles = AppTheme::ALL
            .into_iter()
            .enumerate()
            .map(|(index, theme)| {
                let on = index == selected;
                let (name, about) = match theme {
                    AppTheme::Quiet => ("Quiet", "Thin lines and one green"),
                    AppTheme::NeoBrutalism => ("Neo-brutalism", "Thick ink and hard shadows"),
                    AppTheme::Console => ("Console", "Printer paper, or an amber screen"),
                };
                let raised = palette.raised;
                div()
                    .id(("theme", index))
                    .flex_1()
                    .min_w_0()
                    .p(rems(0.5))
                    .flex()
                    .flex_col()
                    .gap(rems(0.4))
                    .border_2()
                    .border_color(if on {
                        palette.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .rounded(palette.corner(8.))
                    .cursor(CursorStyle::PointingHand)
                    .when(!on, |tile| tile.hover(move |style| style.bg(raised)))
                    .child(theme_sample(&Palette::new(theme, palette.dark)))
                    .child(
                        div()
                            .child(div().font_weight(palette.strong()).child(name))
                            .child(
                                div()
                                    .text_size(rems(0.78))
                                    .text_color(palette.muted)
                                    .child(about),
                            ),
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.use_theme(index, window, cx)),
                    )
            })
            .collect::<Vec<_>>();
        self.dialog(
            palette,
            54.,
            "Themes",
            "ui.theme sets light or dark".to_string(),
            cx,
        )
        .child(
            div()
                .id("themes")
                .overflow_y_scroll()
                .p(rems(0.7))
                .flex()
                .gap(rems(0.5))
                .children(tiles),
        )
        .child(self.dialog_keys(
            &[
                (CoreAction::MoveDown, "next"),
                (CoreAction::Confirm, "use"),
                (CoreAction::Cancel, "keep the old one"),
            ],
            palette,
        ))
        .into_any_element()
    }

    fn keys_card(&self, palette: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let items = &self.settings.actions.items;
        let target = |target: &BindingTarget| match target {
            BindingTarget::Disabled => "(off)".to_string(),
            BindingTarget::Core(action) => action.as_str().replace('-', " "),
            BindingTarget::Configured(id) => items
                .iter()
                .find(|item| item.id.as_ref() == Some(id))
                .map_or_else(|| id.clone(), |item| item.label.clone()),
        };
        let groups = BindingContext::ORDERED.iter().filter_map(|&context| {
            let bindings = self.settings.keymap.bindings_for_context(context);
            (!bindings.is_empty()).then(|| {
                div()
                    .w(rems(15.))
                    .flex()
                    .flex_col()
                    .gap(rems(0.2))
                    .child(
                        div()
                            .label(palette)
                            .child(context.as_str().replace('-', " ")),
                    )
                    .children(bindings.iter().map(|binding| {
                        div()
                            .flex()
                            .items_center()
                            .gap(rems(0.5))
                            .text_size(rems(0.8))
                            .child(kbd(chord_label(binding.chord), palette))
                            .child(target(&binding.target))
                    }))
            })
        });
        self.dialog(palette, 52., "Keys", "from your config".to_string(), cx)
            .child(
                div()
                    .id("keys-list")
                    .overflow_y_scroll()
                    .track_scroll(&self.overlay_scroll)
                    .p(rems(0.9))
                    .flex()
                    .flex_wrap()
                    .gap(rems(1.2))
                    .children(groups),
            )
            .into_any_element()
    }
}

// ------------------------------------------------------------------ pieces

/// A small page in the theme of `palette`.
fn theme_sample(palette: &Palette) -> impl IntoElement {
    let row = |index: usize, name: &'static str| {
        let on = index == 1;
        div()
            .px(rems(0.4))
            .py(rems(0.12))
            .truncate()
            .border_l(palette.row_edge())
            .border_color(gpui::transparent_black())
            .when(index.is_multiple_of(2), |row| row.bg(palette.stripe))
            .when(on, |row| {
                row.bg(palette.select)
                    .text_color(palette.select_ink)
                    .border_color(palette.accent)
            })
            .child(name)
    };
    div()
        .relative()
        .overflow_hidden()
        .p(rems(0.55))
        .bg(palette.canvas)
        .border_1()
        .border_color(palette.line)
        .rounded(palette.corner(6.))
        .font_family(palette.sans())
        .text_color(palette.ink)
        .text_size(rems(0.8))
        .when(palette.is_neo(), |page| {
            page.child(dots(*palette, None).absolute().inset_0())
        })
        .child(
            div()
                .relative()
                .outlined(palette)
                .when(palette.is_neo(), |card| {
                    card.shadow(palette.hard_shadow(3.))
                })
                .bg(palette.surface)
                .overflow_hidden()
                .children(
                    ["coral-cli", "mangrove", "tidepool"]
                        .into_iter()
                        .enumerate()
                        .map(|(index, name)| row(index, name)),
                )
                .child(
                    div()
                        .p(rems(0.4))
                        .flex()
                        .child(sticker("lang/rust", false, palette)),
                ),
        )
}

/// `Ctrl+Enter` as the glyphs macOS menus use.
fn chord_label(chord: gator::keymap::KeyChord) -> String {
    chord
        .as_str()
        .split('+')
        .map(|part| match part {
            "ctrl" => "⌃".to_string(),
            "alt" => "⌥".to_string(),
            "shift" => "⇧".to_string(),
            "super" => "⌘".to_string(),
            "enter" => "↵".to_string(),
            "esc" => "esc".to_string(),
            "left" => "←".to_string(),
            "right" => "→".to_string(),
            "up" => "↑".to_string(),
            "down" => "↓".to_string(),
            "backspace" => "⌫".to_string(),
            "tab" => "⇥".to_string(),
            key if key.len() == 1 => key.to_uppercase(),
            key => key.to_string(),
        })
        .collect()
}

/// The full name of a sort mode, for the menu.
fn sort_name(mode: SortMode) -> &'static str {
    match mode {
        SortMode::Match => "Best match",
        SortMode::AlphaAsc => "Name, A to Z",
        SortMode::AlphaDesc => "Name, Z to A",
        SortMode::CreatedAsc => "Created, oldest first",
        SortMode::CreatedDesc => "Created, newest first",
        SortMode::ModifiedAsc => "Modified, oldest first",
        SortMode::ModifiedDesc => "Modified, newest first",
        SortMode::AccessedDesc => "Last opened here",
        SortMode::Recents => "Recent: opened or modified",
    }
}

/// `org/qlik-trial` as `qlik-trial`: the dot already carries the group.
fn short_tag(tag: &str) -> String {
    tag.rsplit('/').next().unwrap_or(tag).to_string()
}

/// `2026-12-24 21:45` in the least text that still says when: the time for
/// today, the day for this year, else the month.
fn short_date(date: &str, today: &str) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let (day, time) = date.split_once(' ').unwrap_or((date, ""));
    if day == today && !time.is_empty() {
        return time.to_string();
    }
    let parts = day.split('-').collect::<Vec<_>>();
    let month = parts
        .get(1)
        .and_then(|month| month.parse::<usize>().ok())
        .and_then(|month| MONTHS.get(month.checked_sub(1)?));
    match (parts.as_slice(), month) {
        ([year, _, day], Some(month)) if today.starts_with(year) => format!("{month} {day}"),
        ([year, _, _], Some(month)) => format!("{month} {year}"),
        _ => date.to_string(),
    }
}

pub fn plain_input(state: &Entity<gpui_component::input::InputState>) -> Input {
    Input::new(state)
        .appearance(false)
        .bordered(false)
        .focus_bordered(false)
        .px_0()
}

pub fn picker_row(index: usize, selected: bool, palette: &Palette) -> Stateful<Div> {
    let raised = palette.raised;
    div()
        .id(("pick", index))
        .flex()
        .items_center()
        .gap(rems(0.6))
        .pl(rems(0.7))
        .pr(rems(0.9))
        .py(rems(0.28))
        .border_l(palette.row_edge())
        .border_color(gpui::transparent_black())
        .cursor(CursorStyle::PointingHand)
        .map(|row| {
            if selected {
                row.bg(palette.select)
                    .text_color(palette.select_ink)
                    .border_color(palette.accent)
            } else {
                row.hover(move |style| style.bg(raised))
            }
        })
}

fn tab_strip(
    id: &'static str,
    tabs: Vec<(String, Option<String>)>,
    active: usize,
    scroll: Option<&gpui::ScrollHandle>,
    palette: &Palette,
    pick: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let pick = std::rc::Rc::new(pick);
    let palette = *palette;
    div()
        .id(id)
        .flex_none()
        .flex()
        .gap(rems(0.3))
        .px(rems(0.9))
        .pb(rems(0.45))
        .overflow_x_scroll()
        .when_some(scroll, |strip, scroll| strip.track_scroll(scroll))
        .children(
            tabs.into_iter()
                .enumerate()
                .map(move |(index, (label, path))| {
                    let pick = pick.clone();
                    div()
                        .id((id, index))
                        .flex_none()
                        .max_w(rems(16.))
                        .truncate()
                        .px(rems(0.5))
                        .text_size(rems(0.8))
                        .border(palette.edge())
                        .rounded(palette.corner(6.))
                        .when(palette.is_neo(), |tab| tab.font_weight(FontWeight::BOLD))
                        .cursor(CursorStyle::PointingHand)
                        .map(|tab| {
                            if index == active {
                                tab.bg(palette.select)
                                    .text_color(palette.select_ink)
                                    .border_color(if palette.is_neo() {
                                        palette.line
                                    } else {
                                        palette.select
                                    })
                            } else {
                                tab.text_color(palette.muted)
                                    .border_color(gpui::transparent_black())
                                    .hover(move |style| style.bg(palette.raised))
                            }
                        })
                        .child(label)
                        .when_some(path, |tab, path| tab.tooltip(tip(path)))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            pick(&index, window, cx);
                        })
                }),
        )
}

fn section(title: &str, lines: &[String], palette: &Palette) -> AnyElement {
    if lines.is_empty() {
        return div().into_any_element();
    }
    div()
        .pb(rems(0.6))
        .child(div().label(palette).pb(rems(0.1)).child(title.to_string()))
        .child(
            div()
                .font_family(MONO)
                .text_size(rems(0.8))
                .children(lines.iter().map(|line| div().child(line.clone()))),
        )
        .into_any_element()
}

/// The branches that `erd` draws between the names.
fn is_tree_line(text: &str) -> bool {
    text.chars()
        .all(|ch| ch.is_whitespace() || ('\u{2500}'..='\u{257f}').contains(&ch))
}

fn tree_lines(lines: &[Vec<StyledSegment>], palette: &Palette) -> AnyElement {
    div()
        .font_family(MONO)
        .text_size(rems(0.8))
        .line_height(relative(1.3))
        .children(lines.iter().map(|line| {
            let mut text = String::new();
            let mut highlights = Vec::new();
            for segment in line {
                let start = text.len();
                text.push_str(&segment.text);
                highlights.push((
                    start..text.len(),
                    HighlightStyle {
                        color: if is_tree_line(&segment.text) {
                            Some(palette.line)
                        } else {
                            segment
                                .color
                                .as_deref()
                                .map(|color| segment_color(color, palette))
                        },
                        font_weight: segment.bold.then_some(FontWeight::BOLD),
                        ..Default::default()
                    },
                ));
            }
            if text.is_empty() {
                text.push(' ');
                highlights.clear();
            }
            div()
                .whitespace_nowrap()
                .child(StyledText::new(text).with_highlights(highlights))
        }))
        .into_any_element()
}

fn github_body(page: &GithubPage, palette: &Palette) -> AnyElement {
    let facts = page.summary.as_ref().map(|summary| {
        [
            summary.language.clone(),
            summary
                .default_branch
                .as_ref()
                .map(|branch| format!("{BRANCH_ICON} {branch}")),
            summary.stars.map(|stars| format!("\u{f005} {stars}")),
            summary.forks.map(|forks| format!("\u{f126} {forks}")),
            summary
                .open_issues
                .map(|issues| format!("\u{f41b} {issues} open")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
    });
    let description = page
        .summary
        .as_ref()
        .and_then(|summary| summary.description.clone());
    div()
        .children(description.map(|text| div().font_weight(FontWeight::BOLD).child(text)))
        .children(facts.map(|facts| {
            div()
                .flex()
                .flex_wrap()
                .gap(rems(1.))
                .py(rems(0.3))
                .font_family(MONO)
                .text_size(rems(0.74))
                .text_color(palette.muted)
                .children(facts)
        }))
        .children(page.readme.as_ref().map(|readme| {
            div().max_w(rems(52.)).text_size(rems(0.88)).child({
                let repo = page.url.clone();
                let (band, ink) = if palette.is_neo() {
                    (palette.select, palette.select_ink)
                } else {
                    (palette.raised, palette.ink)
                };
                TextView::markdown("readme", readme.clone())
                    .selectable(true)
                    .inline_code_style(gpui::StyleRefinement::default().bg(band).text_color(ink))
                    .on_link_click(move |link, _, _, cx| {
                        if let Some(url) = link_target(link, repo.as_deref()) {
                            cx.open_url(&url);
                        }
                    })
            })
        }))
        .into_any_element()
}

fn git_body(git: &GitSummary, palette: &Palette) -> AnyElement {
    let fact = |label: &str, value: String| {
        div()
            .flex()
            .gap(rems(0.5))
            .child(div().label(palette).child(label.to_string()))
            .child(div().font_family(MONO).text_size(rems(0.8)).child(value))
    };
    div()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap(rems(1.2))
                .pb(rems(0.5))
                .children(git.branch.clone().map(|branch| fact("Branch", branch)))
                .when(git.bare_repository, |line| {
                    line.child(fact("Repository", "bare".to_string()))
                }),
        )
        .children(git.worktrees.as_ref().map(|worktrees| {
            let lines = if worktrees.is_empty() {
                vec!["No worktrees".to_string()]
            } else {
                worktrees
                    .iter()
                    .map(|worktree| format!("{}  {}", worktree.label, worktree.path))
                    .collect()
            };
            section("Worktrees", &lines, palette)
        }))
        .child(section("Recent commits", &git.recent_commits, palette))
        .child(section("Staged changes", &git.staged, palette))
        .child(section("Unstaged changes", &git.unstaged, palette))
        .child(section("Untracked", &git.untracked, palette))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::navigator::row_text;

    fn row(kind: EntryKind, runs: &[(&str, bool)]) -> ResultRow {
        ResultRow {
            id: "id".to_string(),
            kind,
            display: runs
                .iter()
                .map(|(text, hit)| TextRun {
                    text: text.to_string(),
                    hit: *hit,
                })
                .collect(),
            context: None,
            tags: Vec::new(),
            date: None,
            metadata_path: "/tmp".to_string(),
        }
    }

    #[test]
    fn worktree_names_lose_their_icon_and_keep_their_matches() {
        let row = row(
            EntryKind::Worktree,
            &[("\u{e725} ", false), ("nav", true), ("gator main", false)],
        );
        let (text, hits, repo) = name_parts(&row);
        assert_eq!(text, "navgator main");
        assert_eq!(hits, vec![0..3]);
        assert_eq!(&text[repo..], "main");
        assert_eq!(row_text(&row), "\u{e725} navgator main");
    }

    #[test]
    fn highlights_are_ordered_and_cover_the_repo_part() {
        let hit = HighlightStyle {
            background_color: Some(gpui::green()),
            ..Default::default()
        };
        let ranges = name_highlights(std::slice::from_ref(&(2..12)), 9, gpui::black(), hit)
            .into_iter()
            .map(|(range, _)| range)
            .collect::<Vec<_>>();
        assert_eq!(ranges, vec![0..2, 2..9, 9..12]);
    }

    #[test]
    fn dates_use_the_least_text_that_says_when() {
        let short = |date: &str| short_date(date, "2026-12-24");
        assert_eq!(short("2026-12-24 21:45"), "21:45");
        assert_eq!(short("2026-10-03 09:00"), "Oct 03");
        assert_eq!(short("2024-02-11 09:00"), "Feb 2024");
        assert_eq!(short("soon"), "soon");
    }

    #[test]
    fn chords_show_as_mac_glyphs() {
        let label =
            |chord: &str| chord_label(gator::keymap::KeyChord::parse(chord).expect("valid"));
        assert_eq!(label("ctrl+enter"), "⌃↵");
        assert_eq!(label("ctrl+n"), "⌃N");
    }
}
