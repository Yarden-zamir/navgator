//! Websites above the canvas of the app, each in a frame. A page may only show
//! what [`offer`] knows: most of the web refuses to be in a frame.

use gpui::{Bounds, Pixels};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use web_sys::{HtmlElement, HtmlIFrameElement};

/// So many pages stay warm.
const WARM: usize = 3;

type Find = Box<dyn Fn(&str) -> Option<String>>;

#[derive(Default)]
struct Frames {
    find: Option<Find>,
    /// The address of the site and its frame, the last one used at the end.
    open: Vec<(String, HtmlIFrameElement)>,
    /// One for each row of previews at most.
    shown: Vec<String>,
    covered: bool,
    dark: bool,
    /// The app says something at the lower edge.
    says: bool,
}

thread_local! {
    static FRAMES: RefCell<Frames> = RefCell::default();
}

/// `find` gives the place of a website that this page can show.
pub fn offer(find: impl Fn(&str) -> Option<String> + 'static) {
    FRAMES.with_borrow_mut(|frames| frames.find = Some(Box::new(find)));
}

pub fn has(url: &str) -> bool {
    FRAMES.with_borrow(|frames| frames.find.as_ref().is_some_and(|find| find(url).is_some()))
}

/// Load a site that [`has`] knows. `loaded` comes at once for a warm one.
pub fn load(url: &str, loaded: impl FnOnce() + 'static) {
    let warm = FRAMES.with_borrow_mut(|frames| {
        let at = frames.open.iter().position(|(open, _)| open == url);
        let one = at.map(|at| frames.open.remove(at));
        let warm = one.is_some();
        frames.open.extend(one);
        warm
    });
    if warm {
        return loaded();
    }
    let place = FRAMES.with_borrow(|frames| frames.find.as_ref().and_then(|find| find(url)));
    let (Some(place), Some(frame)) = (place, frame()) else {
        return;
    };
    frame.set_title(url);
    let inside = frame.clone();
    let done = Closure::once_into_js(move || {
        give_back_the_keyboard(&inside);
        dress(&inside, FRAMES.with_borrow(|frames| frames.dark));
        loaded();
    });
    frame.set_onload(Some(done.unchecked_ref()));
    frame.set_src(&place);
    FRAMES.with_borrow_mut(|frames| {
        if frames.open.len() >= WARM {
            frames.open.remove(0).1.remove();
        }
        frames.open.push((url.to_string(), frame));
        frames.draw();
    });
}

pub fn reload(url: &str) {
    FRAMES.with_borrow(|frames| {
        if let Some((_, frame)) = frames.open.iter().find(|(open, _)| open == url) {
            frame.set_src(&frame.src());
        }
    });
}

pub fn forget() {
    FRAMES.with_borrow_mut(|frames| {
        for (_, frame) in frames.open.drain(..) {
            frame.remove();
        }
    });
}

/// Put a site at its place in the window.
pub fn place(url: &str, bounds: Bounds<Pixels>) {
    FRAMES.with_borrow_mut(|frames| {
        if let Some((_, frame)) = frames.open.iter().find(|(open, _)| open == url) {
            let sides = [
                ("left", bounds.origin.x),
                ("top", bounds.origin.y),
                ("width", bounds.size.width),
                ("height", bounds.size.height),
            ];
            for (name, value) in sides {
                set(frame, name, &format!("{}px", f32::from(value)));
            }
        }
        if !frames.shown.iter().any(|have| have == url) {
            frames.shown.push(url.to_string());
        }
        frames.draw();
    });
}

pub fn hide(url: &str) {
    FRAMES.with_borrow_mut(|frames| {
        frames.shown.retain(|have| have != url);
        frames.draw();
    });
}

/// Scroll a site from outside, by lines of text.
pub fn scroll(url: &str, lines: f32) {
    FRAMES.with_borrow(|frames| {
        let frame = frames.open.iter().find(|(open, _)| open == url);
        if let Some(inside) = frame.and_then(|(_, frame)| frame.content_window()) {
            // A site from elsewhere does not let us, and then nothing moves.
            let _ = inside.scroll_by_with_x_and_y(0., f64::from(lines) * 20.);
        }
    });
}

/// The canvas cannot draw above a frame. So a frame goes away below a dialog,
/// and leaves room for a message.
pub fn make_room(covered: bool, says: bool) {
    FRAMES.with_borrow_mut(|frames| {
        if (frames.covered, frames.says) != (covered, says) {
            (frames.covered, frames.says) = (covered, says);
            frames.draw();
        }
    });
}

pub fn look(dark: bool) {
    FRAMES.with_borrow_mut(|frames| {
        if frames.dark != dark {
            frames.dark = dark;
            for (_, frame) in &frames.open {
                dress(frame, dark);
            }
        }
    });
}

/// Tell a site to be light or dark, whatever the system says.
fn dress(frame: &HtmlIFrameElement, dark: bool) {
    let page = frame
        .content_document()
        .and_then(|page| page.document_element());
    if let Some(page) = page {
        let scheme = if dark { "dark" } else { "light" };
        // It only fails for a name that is not valid.
        let _ = page.set_attribute("style", &format!("color-scheme:{scheme}"));
    }
}

impl Frames {
    fn draw(&self) {
        for (url, frame) in &self.open {
            let shows = !self.covered && self.shown.contains(url);
            set(
                frame,
                "visibility",
                if shows { "visible" } else { "hidden" },
            );
            set(
                frame,
                "clip-path",
                if self.says { "inset(0 0 56px)" } else { "none" },
            );
        }
    }
}

fn set(frame: &HtmlIFrameElement, name: &str, value: &str) {
    // It only fails for a style that nobody may change.
    let _ = frame.style().set_property(name, value);
}

fn frame() -> Option<HtmlIFrameElement> {
    let document = web_sys::window()?.document()?;
    let frame = document.create_element("iframe").ok()?;
    let frame = frame.dyn_into::<HtmlIFrameElement>().ok()?;
    for (name, value) in [
        ("position", "fixed"),
        ("border", "0"),
        ("visibility", "hidden"),
    ] {
        set(&frame, name, value);
    }
    document.body()?.append_child(&frame).ok()?;
    Some(frame)
}

/// Esc in a site goes back to the app, as on the Mac.
fn give_back_the_keyboard(frame: &HtmlIFrameElement) {
    let Some(inside) = frame.content_window() else {
        return;
    };
    let back = Closure::<dyn Fn(web_sys::KeyboardEvent)>::new(|event: web_sys::KeyboardEvent| {
        let document = web_sys::window().and_then(|window| window.document());
        // gpui listens for keys on a hidden text field.
        let field = document.and_then(|document| document.query_selector("textarea").ok()?);
        if let (true, Some(field)) = (event.key() == "Escape", field) {
            let _ = field.unchecked_into::<HtmlElement>().focus();
        }
    });
    // A site from elsewhere does not let us listen, and keeps its keys.
    let _ = inside.add_event_listener_with_callback("keydown", back.as_ref().unchecked_ref());
    back.forget();
}
