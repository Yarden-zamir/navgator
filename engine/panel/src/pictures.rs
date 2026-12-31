//! Pictures of items: logos, favicons, avatars and app icons. Someone else
//! downloads, decodes and sizes them; a view only takes what is there and
//! draws a glyph or a letter until then.

use gpui::RenderImage;
use navgator_core::item::{Icon, Item};
use std::sync::Arc;

/// What needs a picture.
#[derive(Clone, Copy, Debug)]
pub enum Subject<'a> {
    /// Its logo or favicon can come from any part of the item.
    Item(&'a Item),
    /// The icon of an action, a tab or a menu row.
    Icon(&'a Icon),
    /// A picture in a text or a picture file, by its address or path. It keeps
    /// its shape and is at most as wide as asked.
    Photo(&'a str),
    /// The same in a text, which a stranger can have written. Of the files on
    /// this disk, it may only show those in this folder.
    InText(&'a str, Option<&'a str>),
}

/// A black logo does not show on a dark theme, and a white one not on a light
/// theme. There it gets a plate behind it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shade {
    #[default]
    Any,
    Dark,
    Light,
}

#[derive(Clone)]
pub struct Picture {
    /// BGRA, not premultiplied, as gpui wants it.
    pub image: Arc<RenderImage>,
    pub shade: Shade,
}

pub trait Pictures: Send + Sync + 'static {
    /// The picture, if it is in memory, at `px` pixels: twice the points. Runs
    /// while drawing: it must return at once, and may start to load what is
    /// missing. When a picture arrives, call `cx.refresh_windows()`.
    fn get(&self, subject: Subject, px: u32) -> Option<Picture>;
}

pub struct NoPictures;

impl Pictures for NoPictures {
    fn get(&self, _: Subject, _: u32) -> Option<Picture> {
        None
    }
}
