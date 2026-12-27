//! The logos of the made-up projects, drawn from their SVG when first seen.

use gpui::SvgRenderer;
use navgator_app::pictures::{Picture, Pictures, Shade, Subject};
use navgator_core::item::Icon;
use navgator_demo::page::logo;
use std::{collections::HashMap, sync::Mutex};

pub struct Logos {
    svg: SvgRenderer,
    drawn: Mutex<HashMap<(String, u32), Picture>>,
}

impl Logos {
    pub fn new(svg: SvgRenderer) -> Self {
        Self {
            svg,
            drawn: Mutex::default(),
        }
    }
}

impl Pictures for Logos {
    fn get(&self, subject: Subject, px: u32) -> Option<Picture> {
        let icon = match subject {
            Subject::Item(item) => item.icon.as_ref(),
            Subject::Icon(icon) => Some(icon),
            // The texts of the demo have no pictures.
            Subject::Photo(_) | Subject::InText(..) => None,
        };
        let Some(Icon::Url(url)) = icon else {
            return None;
        };
        let mut drawn = self.drawn.lock().expect("a page has one thread");
        if let Some(known) = drawn.get(&(url.clone(), px)) {
            return Some(known.clone());
        }
        let svg = logo::at(url)?.as_bytes();
        let image = self
            .svg
            .render_single_frame(svg, px as f32 / logo::SIDE)
            .ok()?;
        let picture = Picture {
            image,
            shade: Shade::Any,
        };
        drawn.insert((url.clone(), px), picture.clone());
        Some(picture)
    }
}
