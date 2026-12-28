//! The demo as a browser page. The page around it talks to the functions here;
//! `site/demo/index.html` is where they meet.
#![cfg(target_family = "wasm")]

mod pictures;

use gpui::{App, AsyncApp, WindowHandle};
use gpui_component::Root;
use navgator_app::{shell::PaneId, ui::Ui};
use navgator_core::{
    config::FILE,
    edit,
    host::{Change, Host},
    problem::Problem,
    world::{Job, Place},
};
use navgator_demo::{page, Memory, NOW};
use serde_json::{json, Value};
use std::{cell::RefCell, sync::Arc};
use wasm_bindgen::prelude::*;

#[derive(Clone)]
struct Page {
    host: Arc<Host>,
    window: WindowHandle<Root>,
    cx: AsyncApp,
}

thread_local! {
    static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

/// Do something with the app, once it is there. The app may call the page
/// around it meanwhile, which comes back in here, so nothing stays borrowed.
fn with<T>(then: impl FnOnce(&mut Page) -> T) -> Option<T> {
    let page = PAGE.with_borrow(Clone::clone);
    page.map(|mut page| then(&mut page))
}

/// After this turn of the page, or later. The job runs on the one thread that
/// a page has.
fn after(milliseconds: u32, job: Job) {
    let window = web_sys::window().expect("a page has a window");
    let wait = i32::try_from(milliseconds).unwrap_or(i32::MAX);
    window
        .set_timeout_with_callback_and_timeout_and_arguments_0(
            Closure::once_into_js(job).unchecked_ref(),
            wait,
        )
        .expect("a page has timers");
}

/// The day of the demo stands still, but its seconds pass.
fn now() -> i64 {
    let time = web_sys::window().and_then(|window| window.performance());
    NOW + time.map_or(0, |time| (time.now() / 1000.) as i64)
}

/// Start the app. `changed` hears about each new config, and `ready` comes
/// once the app is there.
#[wasm_bindgen]
pub fn start(theme: String, mode: String, changed: js_sys::Function, ready: js_sys::Function) {
    std::panic::set_hook(Box::new(|panic| {
        web_sys::console::error_1(&panic.to_string().into());
    }));
    let memory = Memory::new(|job| after(0, job)).clock(now);
    let host = page::host(memory, Arc::new(after));
    // The first frame has the look of the page around it.
    let _ = set_look(&host, &theme, &mode);
    let (send, mut news) = tokio::sync::mpsc::unbounded_channel();
    host.on_change(move |change| {
        if *change == Change::Config {
            // Nobody listens once the page goes away.
            let _ = send.send(());
        }
    });
    navgator_app::platform::frames::offer(|url| {
        let name = page::site_name(url)?;
        Some(format!("sites/{name}/"))
    });
    navgator_app::run_in_page(Arc::clone(&host), move |window, cx: &mut App| {
        let pictures = Arc::new(pictures::Logos::new(cx.svg_renderer()));
        Ui::change(cx, |ui| ui.pictures = pictures);
        let cx = cx.to_async();
        cx.spawn(async move |_| {
            while news.recv().await.is_some() {
                // The page around the demo may be gone.
                let _ = changed.call0(&JsValue::NULL);
            }
        })
        .detach();
        PAGE.set(Some(Page { host, window, cx }));
        let _ = ready.call0(&JsValue::NULL);
    });
}

fn text_of(host: &Host) -> Result<String, Problem> {
    let text = host.world().read(Place::Config, FILE)?;
    Ok(text.unwrap_or_default())
}

/// The same config with these values.
fn with_values<const N: usize>(text: &str, values: [(&str, Value); N]) -> Result<String, Problem> {
    let set = |text: String, (key, value): (&str, Value)| edit::set_path(&text, key, &value);
    values.into_iter().try_fold(text.to_string(), set)
}

fn set_look(host: &Arc<Host>, theme: &str, mode: &str) -> Result<(), Problem> {
    let old = text_of(host)?;
    let text = with_values(&old, [("look.theme", json!(theme)), ("look.mode", json!(mode))])?;
    if text == old {
        return Ok(());
    }
    host.write_config(&text)
}

/// What went wrong, for the page to show. Nothing when all is well.
fn said(result: Option<Result<(), Problem>>) -> Option<String> {
    result?.err().map(|problem| problem.to_string())
}

#[wasm_bindgen]
pub fn look(theme: &str, mode: &str) -> Option<String> {
    said(with(|page| set_look(&page.host, theme, mode)))
}

/// Theme, mode and density, as the config has them.
#[wasm_bindgen]
pub fn looks() -> Vec<String> {
    let names = with(|page| {
        let look = page.host.config().look.clone();
        let word = |value: Value| value.as_str().unwrap_or_default().to_string();
        vec![look.theme, word(json!(look.mode)), word(json!(look.density))]
    });
    names.unwrap_or_default()
}

#[wasm_bindgen]
pub fn config() -> String {
    with(|page| text_of(&page.host).unwrap_or_default()).unwrap_or_default()
}

#[wasm_bindgen]
pub fn set_config(text: &str) -> Option<String> {
    said(with(|page| page.host.write_config(text)))
}

/// Show the projects or the servers, in the look that is on now.
#[wasm_bindgen]
pub fn show(what: &str) -> Option<String> {
    let text = match what {
        "servers" => page::SERVERS,
        _ => page::PROJECTS,
    };
    let result = with(|page| {
        let look = page.host.config().look.clone();
        let values = [
            ("look.theme", json!(look.theme)),
            ("look.mode", json!(look.mode)),
            ("look.density", json!(look.density)),
        ];
        page.host.write_config(&with_values(text, values)?)
    });
    search("");
    said(result)
}

/// Type this into the search box.
#[wasm_bindgen]
pub fn search(text: &str) {
    with(|page| {
        let window = page.window;
        let shown = window.update(&mut page.cx, |root, window, cx| {
            navgator_app::shell(root).update(cx, |shell, cx| {
                shell.focus(PaneId::List, window, cx);
                shell.set_search(text, window, cx);
            });
        });
        shown.expect("the window of the page never closes");
    });
}
