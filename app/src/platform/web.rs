//! A browser page: the app is always there, and nothing can start a program.

use crate::shell::Request;
use gpui::{App, ClipboardItem, Window, WindowOptions};
use navgator_core::{host::Host, plugin::Effect, problem::Problem};
use std::sync::Arc;

/// After it hides, the app starts over at once.
pub const ALWAYS_THERE: bool = true;

pub fn bring_up(_: &mut Window, _: &mut App) {}

pub fn hide(_: &Window) {}

pub fn quit(_: &mut App) {}

pub fn set_hotkey(_: &str) -> Result<(), Problem> {
    Ok(())
}

/// A page has no login.
pub fn starts_at_login() -> Option<bool> {
    None
}

pub fn set_start_at_login(_: bool) -> Result<(), Problem> {
    Ok(())
}

pub fn reduce_motion() -> bool {
    web_sys::window()
        .and_then(|window| {
            window
                .match_media("(prefers-reduced-motion: reduce)")
                .ok()?
        })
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
        Effect::OpenUrl(url) => {
            cx.open_url(&url);
            String::new()
        }
        Effect::Copy(text) => {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            String::new()
        }
        Effect::Launch { program, args, .. } => would(&program, &args),
        Effect::Terminal {
            program: Some(program),
            args,
            ..
        } => format!("{} in a terminal", would(&program, &args)),
        // The shell goes on with these.
        Effect::Action(_) => String::new(),
        Effect::Terminal { folder, .. } => format!(
            "Demo: this would open a terminal in {}",
            folder.unwrap_or_default()
        ),
    }));
}

/// Open the app as the whole page.
pub fn run_in_page(host: Arc<Host>, on_ready: impl FnOnce() + 'static) {
    gpui_platform::single_threaded_web().run(move |cx: &mut App| {
        crate::init(&host.config(), cx);
        let opening = cx.open_window(WindowOptions::default(), move |window, cx| {
            crate::open(host, window, cx)
        });
        cx.spawn(async move |cx| {
            let window = opening.await.expect("the page opens");
            window
                .update(cx, |root, window, cx| {
                    crate::shell(root)
                        .update(cx, |shell, cx| shell.request(Request::Show, window, cx));
                })
                .expect("the page is open");
            on_ready();
        })
        .detach();
    });
}
