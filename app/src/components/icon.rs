//! Icons: a picture when there is one, else a glyph, else the first letter.

use crate::{
    pictures::{Shade, Subject},
    theme::{hue_of, Palette, MONO},
    ui::Ui,
};
use gpui::{div, img, prelude::*, px, rems, Div, Hsla, SharedString};
use navgator_core::item::{kind, Icon, Item};

/// A glyph in a box that has the width of every other icon.
pub fn glyph(sign: impl Into<SharedString>, ui: &Ui) -> Div {
    div()
        .flex_none()
        .w(rems(ui.size.icon * 1.2))
        .flex()
        .items_center()
        .justify_center()
        .font_family(MONO)
        .font_weight(gpui::FontWeight::NORMAL)
        .text_size(rems(ui.size.icon))
        .child(sign.into())
}

/// A colored letter, for something that should have a picture.
pub fn tile(name: &str, ui: &Ui) -> Div {
    let color = ui.palette.hue(hue_of(name));
    let letter = name
        .chars()
        .find(|ch| ch.is_alphanumeric())
        .map_or_else(|| "·".to_string(), |ch| ch.to_uppercase().to_string());
    div()
        .flex_none()
        .w(rems(ui.size.icon * 1.2))
        .flex()
        .justify_center()
        .child(
            div()
                .size(rems(ui.size.icon * 1.1))
                .flex()
                .items_center()
                .justify_center()
                .rounded(ui.palette.corner() * 0.6)
                .bg(color.opacity(0.22))
                .text_color(color)
                .font_family(MONO)
                .font_weight(gpui::FontWeight::BOLD)
                .text_size(rems(ui.size.icon * 0.72))
                .child(letter),
        )
}

/// A picture in the box of an icon, on a plate where it would not show.
fn picture(subject: Subject, ui: &Ui) -> Option<Div> {
    let side = ui.size.icon * 1.1;
    let found = ui
        .pictures
        .get(subject, (side * ui.rem * 2.).round() as u32)?;
    let palette = &ui.palette;
    let plate = match found.shade {
        Shade::Dark if palette.dark => Some(gpui::white().opacity(0.9)),
        Shade::Light if !palette.dark => Some(gpui::black().opacity(0.75)),
        _ => None,
    };
    Some(
        div()
            .flex_none()
            .w(rems(ui.size.icon * 1.2))
            .flex()
            .justify_center()
            .child(
                div()
                    .rounded(palette.corner() * 0.6)
                    .when_some(plate, |frame, plate| frame.bg(plate).p(px(1.)))
                    .child(
                        img(found.image)
                            .size(rems(side))
                            .rounded(palette.corner() * 0.6),
                    ),
            ),
    )
}

/// `name` gives the letter while a picture is missing.
pub fn icon(icon: &Icon, name: &str, ui: &Ui) -> Div {
    match icon {
        Icon::Glyph(sign) => glyph(sign.clone(), ui),
        _ => picture(Subject::Icon(icon), ui).unwrap_or_else(|| match icon {
            Icon::App(app) => tile(app_name(app), ui),
            _ => tile(name, ui),
        }),
    }
}

/// `Xcode` for `/Applications/Xcode.app` and for `com.apple.Xcode`.
fn app_name(app: &str) -> &str {
    let file = app.trim_end_matches(".app").rsplit('/').next();
    file.and_then(|name| name.rsplit('.').next()).unwrap_or(app)
}

/// The icon of an item: its picture, its own glyph, or a sign for what it is.
/// A repo shows its language, so that the eye finds it before it reads the
/// name. `plain` is for a selected row, where every glyph has the color of the
/// text.
pub fn item_icon(item: &Item, plain: Option<Hsla>, ui: &Ui) -> Div {
    let quiet = plain.unwrap_or(ui.palette.muted);
    if let Some(Icon::Glyph(sign)) = &item.icon {
        return glyph(sign.clone(), ui).text_color(quiet);
    }
    if let Some(picture) = picture(Subject::Item(item), ui) {
        return picture;
    }
    let sign = match item.kind.as_str() {
        kind::REPO => {
            let lang = item.facts.get("lang");
            let known = lang.and_then(|lang| language(lang, &ui.palette));
            if let Some((sign, color)) = known {
                return glyph(sign, ui).text_color(plain.unwrap_or(color));
            }
            "\u{f401}"
        }
        kind::GROUP => "\u{f07c}",
        kind::WORKTREE => "\u{e725}",
        kind::BRANCH => "\u{f0c2}",
        kind::FOLDER => "\u{f07b}",
        kind::FILE => "\u{f15b}",
        _ => return tile(&item.name, ui),
    };
    glyph(sign, ui).text_color(quiet)
}

/// The logo of a language and its color.
pub fn language(name: &str, palette: &Palette) -> Option<(&'static str, Hsla)> {
    let (sign, hue) = match name.to_ascii_lowercase().as_str() {
        "rust" => ("\u{e7a8}", 18.),
        "typescript" => ("\u{e628}", 212.),
        "javascript" => ("\u{e781}", 48.),
        "go" => ("\u{e627}", 190.),
        "python" => ("\u{e73c}", 208.),
        "swift" => ("\u{e755}", 14.),
        "markdown" | "mdx" => ("\u{e73e}", 230.),
        "shell" | "bash" | "zsh" => ("\u{e795}", 120.),
        "java" => ("\u{e738}", 8.),
        "kotlin" => ("\u{e634}", 268.),
        "ruby" => ("\u{e739}", 355.),
        "c" => ("\u{e61e}", 215.),
        "c++" => ("\u{e61d}", 215.),
        "c#" => ("\u{f031b}", 270.),
        "html" => ("\u{e736}", 16.),
        "css" | "scss" => ("\u{e749}", 205.),
        "php" => ("\u{e73d}", 240.),
        "lua" => ("\u{e620}", 225.),
        "nix" => ("\u{f313}", 205.),
        "zig" => ("\u{e6a9}", 36.),
        "dart" => ("\u{e798}", 195.),
        "elixir" => ("\u{e62d}", 275.),
        "haskell" => ("\u{e777}", 280.),
        "vue" => ("\u{e6a0}", 150.),
        "svelte" => ("\u{e697}", 14.),
        "dockerfile" => ("\u{e7b0}", 205.),
        _ => return None,
    };
    Some((sign, palette.hue(hue / 360.)))
}

#[cfg(test)]
mod tests {
    use super::app_name;

    #[test]
    fn an_app_has_a_name_in_every_form() {
        for app in ["/Applications/Xcode.app", "com.apple.Xcode", "Xcode"] {
            assert_eq!(app_name(app), "Xcode");
        }
    }
}
