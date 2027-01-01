//! A browser page: the app is always there, and nothing can start a program.

pub mod frames;

pub use frames::make_room;

use crate::shell::Request;
use gpui::{App, ClipboardItem, Window, WindowHandle, WindowOptions};
use gpui_component::Root;
use navgator_core::{
    host::Host,
    plugin::{Effect, Hand},
    problem::Problem,
    product::Product,
};
use std::sync::Arc;

/// After it hides, the app starts over at once.
pub const ALWAYS_THERE: bool = true;

/// A page measures itself.
pub const fn typed() {}

/// Only the tests of the Mac draw without a screen.
pub const fn is_offscreen() -> bool {
    false
}

/// It is there already.
pub const fn is_coming() -> bool {
    false
}

pub fn bring_up(_: Option<&str>, _: &mut Window, _: &mut App) {}

/// Nothing hides, but the page around the app may take the keyboard back.
pub fn hide(_: &Window) {
    let event = web_sys::Event::new("engine:hide");
    if let (Some(window), Ok(event)) = (web_sys::window(), event) {
        // It only fails for an event that is under way already.
        let _ = window.dispatch_event(&event);
    }
}

/// Only the keyboards of Apple have a Command key.
pub fn control_is_command() -> bool {
    web_sys::window()
        .and_then(|window| window.navigator().platform().ok())
        .is_some_and(|name| !name.starts_with("Mac") && !name.starts_with("iP"))
}

pub fn quit(_: &mut App) {}

/// A page cannot see them.
pub fn layouts() -> Vec<(String, String)> {
    Vec::new()
}

pub fn set_hotkey(_: &str) -> Result<(), Problem> {
    Ok(())
}

pub fn press(_: &str) -> Result<(), Problem> {
    Ok(())
}

pub fn set_shortcuts(
    _: &std::collections::BTreeMap<String, navgator_core::config::Shortcut>,
) -> Result<(), Problem> {
    Ok(())
}

/// A page has no login.
pub fn starts_at_login(_: &Product) -> Option<bool> {
    None
}

pub fn set_start_at_login(_: &Product, _: bool) -> Result<(), Problem> {
    Ok(())
}

pub fn reduce_motion() -> bool {
    web_sys::window()
        .and_then(|window| window.match_media("(prefers-reduced-motion: reduce)").ok()?)
        .is_some_and(|query| query.matches())
}

pub fn perform(
    effect: Effect,
    _terminal: Option<Vec<String>>,
    cx: &mut App,
    done: impl FnOnce(Result<String, Problem>) + Send + 'static,
) {
    let would = |program: &str, args: &[String]| {
        format!("Demo: this would run {program} {}", args.join(" "))
    };
    done(Ok(match effect {
        // The projects are made up, and so are their addresses.
        Effect::OpenUrl(url) => format!("Demo: this would open {url}"),
        Effect::Copy(text) => {
            let said = format!("Copied {text}");
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            said
        }
        Effect::Hand { what, paste } => {
            if let Hand::Text(text) = what {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
            match paste {
                true => "Demo: this would paste it into the app behind the panel".to_string(),
                false => "Copied".to_string(),
            }
        }
        Effect::Edit { path, .. } => format!("Demo: this would open {path}"),
        Effect::Launch { program, args, .. } => would(&program, &args),
        Effect::Terminal { program: Some(program), args, .. } => {
            format!("{} in a terminal", would(&program, &args))
        }
        // The shell goes on with these.
        Effect::Action(_) | Effect::Search(_) | Effect::Set { .. } => String::new(),
        Effect::Terminal { folder, .. } => {
            format!("Demo: this would open a terminal in {}", folder.unwrap_or_default())
        }
    }));
}

/// Open the app as the whole page. `ready` gets its window.
pub fn run_in_page(host: Arc<Host>, ready: impl FnOnce(WindowHandle<Root>, &mut App) + 'static) {
    gpui_platform::single_threaded_web().run(move |cx: &mut App| {
        crate::init(&host.config(), cx);
        let opening = cx
            .open_window(WindowOptions::default(), move |window, cx| crate::open(host, window, cx));
        cx.spawn(async move |cx| {
            let window = opening.await.expect("the page opens");
            window
                .update(cx, |root, window, cx| {
                    crate::shell(root)
                        .update(cx, |shell, cx| shell.request(Request::Show, window, cx));
                })
                .expect("the page is open");
            cx.update(|cx| ready(window, cx));
        })
        .detach();
    });
}
