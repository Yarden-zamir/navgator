//! Icons: a picture when there is one, else a glyph, else the first letter.

use crate::{
    pictures::{Shade, Subject},
    theme::{hue_of, Shapes},
    ui::Ui,
};
use gpui::{div, img, prelude::*, px, rems, Div, FontWeight, Hsla, SharedString};
use navgator_core::item::{kind, Icon, Item};

/// The box of every icon, so that what follows stands in one line.
fn slot(ui: &Ui) -> Div {
    div().flex_none().w(rems(ui.size.icon * 1.2)).flex().justify_center()
}

pub fn glyph(sign: impl Into<SharedString>, ui: &Ui) -> Div {
    slot(ui)
        .items_center()
        .code()
        .font_weight(FontWeight::NORMAL)
        .text_size(rems(ui.size.icon))
        .child(sign.into())
}

/// A colored letter, for something that should have a picture.
fn tile(name: &str, ui: &Ui) -> Div {
    let color = ui.palette.hue(hue_of(name));
    let letter = name.chars().find(|ch| ch.is_alphanumeric()).unwrap_or('·');
    slot(ui).child(
        div()
            .size(rems(ui.size.icon * 1.1))
            .middle()
            .rounded(ui.palette.corner() * 0.6)
            .bg(color.opacity(0.22))
            .text_color(color)
            .code()
            .bold()
            .text_size(rems(ui.size.icon * 0.72))
            .child(letter.to_uppercase().to_string()),
    )
}

/// A picture in the box of an icon, on a plate where it would not show.
fn picture(subject: Subject, ui: &Ui) -> Option<Div> {
    let side = ui.size.icon * 1.1;
    let found = ui.pictures.get(subject, (side * ui.rem * 2.).round() as u32)?;
    let corner = ui.palette.corner() * 0.6;
    let plate = match (found.shade, ui.palette.dark) {
        (Shade::Dark, true) => Some(gpui::white().opacity(0.9)),
        (Shade::Light, false) => Some(gpui::black().opacity(0.75)),
        _ => None,
    };
    let picture = img(found.image).size(rems(side)).rounded(corner);
    let frame = div().rounded(corner).child(picture);
    Some(slot(ui).child(frame.when_some(plate, |frame, plate| frame.bg(plate).p(px(1.)))))
}

/// `name` gives the letter while a picture is missing.
pub fn icon(icon: &Icon, name: &str, ui: &Ui) -> Div {
    if let Icon::Glyph(sign) = icon {
        return glyph(sign.clone(), ui);
    }
    picture(Subject::Icon(icon), ui).unwrap_or_else(|| match icon {
        Icon::App(app) => tile(app_name(app), ui),
        _ => tile(name, ui),
    })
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
/// Whether [`item_icon`] shows a picture now, and not only a sign.
pub fn has_picture(item: &Item, ui: &Ui) -> bool {
    !matches!(item.icon, Some(Icon::Glyph(_))) && picture(Subject::Item(item), ui).is_some()
}

pub fn item_icon(item: &Item, plain: Option<Hsla>, ui: &Ui) -> Div {
    let of_kind = match item.kind.as_str() {
        kind::REPO => "\u{f401}",
        kind::GROUP | kind::SHELF => "\u{f07c}",
        kind::WORKTREE => "\u{e725}",
        kind::BRANCH => "\u{f0c2}",
        kind::FOLDER => "\u{f07b}",
        kind::FILE => "\u{f15b}",
        _ => "",
    };
    let muted = ui.palette.muted;
    let (sign, color) = match &item.icon {
        Some(Icon::Glyph(sign)) => (sign.as_str(), muted),
        _ => {
            if let Some(picture) = picture(Subject::Item(item), ui) {
                return picture;
            }
            let lang = item.fact("lang").filter(|_| item.kind == kind::REPO);
            match lang.and_then(|lang| language(lang, ui)) {
                Some(known) => known,
                None if of_kind.is_empty() => return tile(&item.name, ui),
                None => (of_kind, muted),
            }
        }
    };
    glyph(sign.to_string(), ui).text_color(plain.unwrap_or(color))
}

/// The names of a language and the endings of its files, its logo, and the hue
/// of it.
const LANGUAGES: &[(&str, &str, f32)] = &[
    ("rust rs", "\u{e7a8}", 18.),
    ("typescript ts tsx mts", "\u{e628}", 212.),
    ("javascript js jsx mjs cjs", "\u{e781}", 48.),
    ("go", "\u{e627}", 190.),
    ("python py", "\u{e73c}", 208.),
    ("swift", "\u{e755}", 14.),
    ("markdown md mdx", "\u{e73e}", 230.),
    ("shell sh bash zsh", "\u{e795}", 120.),
    ("java", "\u{e738}", 8.),
    ("kotlin kt", "\u{e634}", 268.),
    ("ruby rb", "\u{e739}", 355.),
    ("c h", "\u{e61e}", 215.),
    ("c++ cpp cc hpp", "\u{e61d}", 215.),
    ("c# cs", "\u{f031b}", 270.),
    ("html", "\u{e736}", 16.),
    ("css scss", "\u{e749}", 205.),
    ("php", "\u{e73d}", 240.),
    ("lua", "\u{e620}", 225.),
    ("nix", "\u{f313}", 205.),
    ("zig", "\u{e6a9}", 36.),
    ("dart", "\u{e798}", 195.),
    ("elixir", "\u{e62d}", 275.),
    ("haskell", "\u{e777}", 280.),
    ("vue", "\u{e6a0}", 150.),
    ("svelte", "\u{e697}", 14.),
    ("dockerfile", "\u{e7b0}", 205.),
];

/// The logo of a language and its color.
fn language(name: &str, ui: &Ui) -> Option<(&'static str, Hsla)> {
    let is = |names: &str| names.split(' ').any(|known| known.eq_ignore_ascii_case(name));
    let (_, sign, hue) = LANGUAGES.iter().find(|(names, ..)| is(names))?;
    Some((sign, ui.palette.hue(hue / 360.)))
}

/// The same for a file, by the end of its name.
pub fn file_language(name: &str, ui: &Ui) -> Option<(&'static str, Hsla)> {
    match name.rsplit_once('.') {
        Some((_, ending)) => language(ending, ui),
        None => language(name, ui).filter(|_| name.eq_ignore_ascii_case("dockerfile")),
    }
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
