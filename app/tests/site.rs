//! Real websites in the real panel, which never gets on the screen. The pages
//! come from a small server in here and report through their title.

use gpui::{
    div, point, prelude::*, px, rgb, size, AnyWindowHandle, App, AppContext, Bounds, Context,
    Entity, VisualTestAppContext, Window, WindowBackgroundAppearance, WindowBounds, WindowKind,
    WindowOptions,
};
use navgator_app::platform::site::{reserve_keys, shield, SiteEvent, Sites, State};
use navgator_core::command::Keymap;
use objc2::{msg_send, rc::Retained, runtime::AnyObject, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSEvent, NSEventModifierFlags, NSEventType,
    NSView, NSWindow,
};
use objc2_foundation::{NSDate, NSPoint, NSRect, NSRunLoop, NSSize, NSString, NSURL};
use objc2_web_kit::{WKWebView, WKWebViewConfiguration};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::RefCell,
    collections::HashMap,
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    rc::Rc,
    sync::{mpsc::Sender, Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const WIDTH: f32 = 900.;
const SIDE: f32 = 300.;
/// It ends as soon as there is an answer. A busy Mac can take long.
const PATIENCE: Duration = Duration::from_secs(60);

struct Panel {
    sites: Entity<Sites>,
    url: Option<String>,
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.url.clone().and_then(|url| {
            self.sites
                .update(cx, |sites, cx| sites.view(&url, window, cx))
        });
        div()
            .size_full()
            .flex()
            .bg(rgb(0x00dd_eeff))
            .child(div().w(px(SIDE)).flex_none())
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .children(page.map(|page| page.expect("gpui takes the page"))),
            )
    }
}

struct Bench {
    cx: VisualTestAppContext,
    window: AnyWindowHandle,
    view: Retained<NSView>,
    panel: Entity<Panel>,
    sites: Entity<Sites>,
    events: Rc<RefCell<Vec<SiteEvent>>>,
    /// Keys that reached the panel.
    keys: Rc<RefCell<Vec<String>>>,
}

fn native_view(window: &Window) -> Retained<NSView> {
    let handle = HasWindowHandle::window_handle(window).expect("a window");
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        panic!("a Mac");
    };
    // SAFETY: gpui keeps the view as long as the window.
    unsafe { Retained::retain(handle.ns_view.cast::<NSView>().as_ptr()) }.expect("a view")
}

impl Bench {
    fn open(cache: &Path, ask: impl FnOnce() + Send + 'static) -> Self {
        let main = MainThreadMarker::new().expect("the main thread");
        // Without this, a test program may still get a Dock icon.
        NSApplication::sharedApplication(main)
            .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        cx.update(|cx| reserve_keys(&Keymap::default(), cx));
        let cache = cache.to_path_buf();
        let sites = cx.update(|cx: &mut App| cx.new(|cx| Sites::new(&cache, false, ask, cx)));
        let shown = sites.clone();
        let opening = cx.update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds {
                        origin: point(px(-10000.), px(-10000.)),
                        size: size(px(WIDTH), px(600.)),
                    })),
                    titlebar: None,
                    focus: false,
                    show: false,
                    kind: WindowKind::PopUp,
                    window_background: WindowBackgroundAppearance::Transparent,
                    ..Default::default()
                },
                move |_, cx| {
                    cx.new(|_| Panel {
                        sites: shown,
                        url: None,
                    })
                },
            )
        });
        cx.run_until_parked();
        let handle = futures::executor::block_on(opening).expect("a window");
        let panel = cx
            .update(|cx| handle.update(cx, |_, _, cx| cx.entity()))
            .expect("the panel");
        let window = AnyWindowHandle::from(handle);
        let view = cx
            .update_window(window, |_, window, _| native_view(window))
            .expect("the window");
        let events = Rc::<RefCell<Vec<SiteEvent>>>::default();
        let keys = Rc::<RefCell<Vec<String>>>::default();
        let (heard, typed) = (Rc::clone(&events), Rc::clone(&keys));
        cx.update(|cx| {
            cx.subscribe(&sites, move |_, event: &SiteEvent, _| {
                heard.borrow_mut().push(event.clone());
            })
            .detach();
            let sites = sites.clone();
            cx.intercept_keystrokes(move |event, window, cx| {
                let key = event.keystroke.unparse(gpui::OperatingSystem::Mac);
                RefCell::borrow_mut(&typed).push(key);
                if sites.read(cx).press(&event.keystroke, window, cx) {
                    cx.stop_propagation();
                }
            })
            .detach();
        });
        let bench = Self {
            cx,
            window,
            view,
            panel,
            sites,
            events,
            keys,
        };
        bench.assert_hidden();
        bench
    }

    fn native(&self) -> Retained<NSWindow> {
        self.view.window().expect("a window")
    }

    fn assert_hidden(&self) {
        assert!(!self.native().isVisible(), "no test may show a window");
    }

    /// Let WebKit and gpui work, and draw as the display would.
    fn pump(&mut self) {
        let soon = NSDate::dateWithTimeIntervalSinceNow(0.005);
        NSRunLoop::currentRunLoop().runUntilDate(&soon);
        self.cx.run_until_parked();
        // SAFETY: gpui draws and places the native views in this method.
        unsafe {
            let nobody = std::ptr::null::<AnyObject>();
            let _: () = msg_send![&*self.view, displayLayer: nobody];
        }
    }

    fn pump_for(&mut self, time: Duration) {
        let start = Instant::now();
        while start.elapsed() < time {
            self.pump();
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < PATIENCE, "no {what}: {:?}", self.events);
            self.pump();
        }
    }

    fn load(&mut self, url: &str) {
        self.sites.update(&mut self.cx, |sites, cx| {
            sites.load(url, size(px(WIDTH - SIDE), px(600.)), cx);
        });
    }

    fn state(&mut self, url: &str) -> Option<State> {
        self.cx.update(|cx| self.sites.read(cx).state(url).cloned())
    }

    fn title(&mut self, url: &str) -> String {
        let title = self.cx.update(|cx| self.sites.read(cx).title(url));
        title.unwrap_or_default()
    }

    fn until_title(&mut self, url: &str, wanted: &str) {
        let start = Instant::now();
        while self.title(url) != wanted {
            let title = self.title(url);
            assert!(
                start.elapsed() < PATIENCE,
                "the title is {title:?} and not {wanted:?}: {:?}",
                self.events
            );
            self.pump();
        }
    }

    fn until_ready(&mut self, url: &str) -> State {
        self.until("end of the load", |bench| {
            !matches!(bench.state(url), None | Some(State::Loading))
        });
        self.state(url).expect("a state")
    }

    fn show(&mut self, url: Option<&str>) {
        let url = url.map(str::to_string);
        self.panel.update(&mut self.cx, |panel, cx| {
            panel.url = url;
            cx.notify();
        });
        self.pump_for(Duration::from_millis(50));
    }

    fn key(&mut self, text: &str, code: u16, flags: NSEventModifierFlags) {
        let window = self.native();
        let text = NSString::from_str(text);
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind, NSPoint::new(0., 0.), flags, 0., window.windowNumber(), None, &text, &text, false, code,
            )
            .expect("an event");
            // The app offers a key with Command as an equivalent first.
            let used = kind == NSEventType::KeyDown
                && flags.contains(NSEventModifierFlags::Command)
                && window.performKeyEquivalent(&event);
            if !used {
                window.sendEvent(&event);
            }
        }
        self.pump_for(Duration::from_millis(60));
    }
}

impl Bench {
    fn click(&mut self, x: f64, y: f64) {
        // A window that is not on the screen passes no click on, so give it to
        // the view that a click there finds.
        let window = self.native();
        let at = NSPoint::new(x, 600. - y);
        // SAFETY: a getter without conditions.
        let frame = window
            .contentView()
            .and_then(|view| unsafe { view.superview() })
            .expect("the frame of the window");
        let target = frame.hitTest(at).expect("a view at this place");
        for (kind, pressure) in [
            (NSEventType::LeftMouseDown, 1.),
            (NSEventType::LeftMouseUp, 0.),
        ] {
            let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                kind, at, NSEventModifierFlags::empty(), 0., window.windowNumber(), None, 0, 1, pressure,
            )
            .expect("an event");
            match kind {
                NSEventType::LeftMouseDown => target.mouseDown(&event),
                _ => target.mouseUp(&event),
            }
            self.pump_for(Duration::from_millis(30));
        }
    }
}

struct Server {
    url: String,
    port: u16,
    calls: Arc<Mutex<HashMap<String, usize>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let calls = Arc::new(Mutex::new(HashMap::new()));
        let count = Arc::clone(&calls);
        thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let count = Arc::clone(&count);
                thread::spawn(move || {
                    let mut bytes = [0; 8192];
                    let read = stream.read(&mut bytes).unwrap_or(0);
                    let text = String::from_utf8_lossy(&bytes[..read]).into_owned();
                    let path = text.split(' ').nth(1).unwrap_or("/").to_string();
                    *count.lock().expect("fine").entry(path.clone()).or_insert(0) += 1;
                    if path == "/never" {
                        thread::sleep(Duration::from_secs(60));
                    }
                    let (status, kind, body) = page(&path);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nX-Frame-Options: DENY\r\n\
                         Access-Control-Allow-Origin: *\r\nContent-Length: {}\r\n\
                         Connection: close\r\n\r\n{body}",
                        body.len()
                    );
                });
            }
        });
        Self {
            url: format!("http://127.0.0.1:{port}"),
            port,
            calls,
        }
    }

    fn at(&self, path: &str) -> String {
        format!("{}{path}", self.url)
    }

    fn calls(&self, path: &str) -> usize {
        let calls = self.calls.lock().expect("fine");
        calls.get(path).copied().unwrap_or(0)
    }
}

fn page(path: &str) -> (&'static str, &'static str, &'static str) {
    let html = "text/html";
    match path {
        "/look" => (
            "200 OK",
            html,
            "<title>x</title><script>
            const dark = matchMedia('(prefers-color-scheme: dark)');
            const tell = () => document.title = (dark.matches ? 'dark ' : 'light ') + innerWidth;
            tell(); onresize = tell; dark.onchange = tell</script>",
        ),
        "/keys" => (
            "200 OK",
            html,
            "<title>x</title><input id=i value=abc><script>
            const seen = [];
            const tell = () => document.title = seen.join(' ') + '|' + i.value;
            onkeydown = e => { seen.push((e.metaKey ? 'cmd-' : '') + e.key); tell() };
            oninput = tell; onfocus = () => i.focus(); i.focus(); tell()</script>",
        ),
        "/link" => (
            "200 OK",
            html,
            "<title>link</title><body style='margin:0'>
            <a target=_blank href=https://a.example/ style='display:block;height:300px'>a</a>
            <a href=/file style='display:block;height:300px'>b</a>",
        ),
        "/missing" => ("404 Not Found", html, "<title>nothing here</title>"),
        "/slow" => ("200 OK", html, "<title>slow</title><p>text<img src=/never>"),
        "/file" => ("200 OK", "application/zip", "PK"),
        "/tricks" => (
            "200 OK",
            html,
            "<title>x</title><a id=a target=_blank href=https://a.example/>a</a><script>
            a.click(); window.open('https://b.example/');
            alert('x');
            setTimeout(() => location = 'vscode://x', 50);
            setTimeout(() => location = 'file:///etc/hosts', 100);
            setTimeout(() => document.title = 'still here', 400)</script>",
        ),
        _ => ("200 OK", html, "<title>hello</title><p>text"),
    }
}

/// The first page of an app asks macOS something, and macOS can wait for the
/// user with the answer.
fn no_page_waits_for_macos(bench: &mut Bench, server: &Server, allow: Sender<()>) {
    let url = server.at("/early");
    let warm_up = |bench: &mut Bench| {
        let sites = bench.sites.clone();
        sites.update(&mut bench.cx, |sites, cx| sites.warm_up(cx));
        bench.cx.update(|cx| sites.read(cx).is_warm())
    };
    assert!(!warm_up(bench), "the question is open");
    bench.load(&url);
    bench.pump_for(Duration::from_millis(200));
    assert_eq!(bench.state(&url), Some(State::Loading));
    assert_eq!(server.calls("/early"), 0);
    bench
        .sites
        .update(&mut bench.cx, |sites, cx| sites.forget(|| {}, cx));
    assert_eq!(bench.state(&url), None);
    allow.send(()).expect("the question is open");
    // The page made ahead is the first one, and it does all that the others do.
    bench.until("page made ahead", |bench| warm_up(bench));
}

fn a_site_that_failed_gets_another_try(bench: &mut Bench) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let address = listener.local_addr().expect("an address");
    drop(listener);
    let url = format!("http://{address}/");
    bench.load(&url);
    assert!(matches!(bench.until_ready(&url), State::Failed(_)));
    bench.load(&url);
    let state = bench.state(&url);
    assert!(matches!(state, Some(State::Failed(_))), "not at once");
    let listener = TcpListener::bind(address).expect("the same port");
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.read(&mut [0; 8192]);
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<p>hi",
            );
        }
    });
    bench.pump_for(Duration::from_millis(1100));
    bench.load(&url);
    assert!(bench.until_ready(&url).is_good());
}

fn a_site_loads_and_follows_the_panel(bench: &mut Bench, server: &Server) {
    let url = server.at("/look");
    bench.load(&url);
    let warm = |bench: &mut Bench| bench.cx.update(|cx| bench.sites.read(cx).is_warm());
    assert!(!warm(bench), "the first site took the page");
    assert_eq!(bench.state(&url), Some(State::Loading));
    let state = bench.until_ready(&url);
    assert_eq!(state, State::Ready { status: Some(200) });
    assert!(state.is_good());
    let width = (WIDTH - SIDE) as i32;
    bench.until_title(&url, &format!("light {width}"));
    bench.show(Some(&url));
    let look = |bench: &mut Bench, dark, zoom| {
        bench
            .sites
            .update(&mut bench.cx, |sites, _| sites.look(dark, zoom));
    };
    look(bench, true, 1.);
    bench.until_title(&url, &format!("dark {width}"));
    look(bench, true, 1.5);
    bench.until_title(&url, &format!("dark {}", width * 2 / 3));
    look(bench, false, 1.);
    bench.until_title(&url, &format!("light {width}"));
    bench
        .sites
        .update(&mut bench.cx, |sites, cx| sites.reload(&url, cx));
    assert_eq!(bench.state(&url), Some(State::Loading));
    bench.until_ready(&url);
    assert_eq!(server.calls("/look"), 2);
    // A second look at a warm page costs nothing.
    bench.load(&url);
    assert!(bench.state(&url).is_some_and(|state| state.is_good()));
}

fn a_failure_says_why(bench: &mut Bench, server: &Server) {
    let missing = server.at("/missing");
    bench.load(&missing);
    let state = bench.until_ready(&missing);
    assert_eq!(state, State::Ready { status: Some(404) });
    assert!(!state.is_good(), "a missing page is no find");
    let closed = TcpListener::bind("127.0.0.1:0").expect("a port");
    let nobody = format!("http://{}/", closed.local_addr().expect("an address"));
    drop(closed);
    for (url, why) in [
        (nobody.as_str(), "connect"),
        ("http://127.0.0.1:1/", "WebKit"),
        (&server.at("/file"), "file"),
        ("ftp://a.example/", "address"),
    ] {
        bench.load(url);
        let State::Failed(problem) = bench.until_ready(url) else {
            panic!("{url} fails");
        };
        assert!(problem.to_string().contains(why), "{url}: {problem}");
    }
}

fn an_endless_page_is_ready_too(bench: &mut Bench, server: &Server) {
    let url = server.at("/slow");
    bench.load(&url);
    bench.until_title(&url, "slow");
    assert_eq!(bench.state(&url), Some(State::Loading));
    bench.cx.advance_clock(Duration::from_secs(3));
    assert!(bench.until_ready(&url).is_good());
}

fn our_keys_never_reach_the_page(bench: &mut Bench, server: &Server) {
    let url = server.at("/keys");
    bench.load(&url);
    bench.until_ready(&url);
    bench.show(Some(&url));
    let sites = bench.sites.clone();
    let focused = bench
        .cx
        .update_window(bench.window, |_, window, cx| {
            sites.update(cx, |sites, cx| sites.focus(window, cx))
        })
        .expect("the window");
    assert!(focused);
    bench.pump_for(Duration::from_millis(100));
    bench.keys.borrow_mut().clear();
    let (none, cmd) = (NSEventModifierFlags::empty(), NSEventModifierFlags::Command);
    bench.key("d", 2, none);
    bench.key("k", 40, cmd);
    bench.key("\u{1b}", 53, none);
    bench.key("a", 0, cmd);
    bench.key("z", 6, none);
    // Select all works, so the last letter replaced the text.
    bench.until_title(&url, "d z|z");
    let keys = bench.keys.borrow().clone();
    for ours in ["cmd-k", "escape", "cmd-a"] {
        assert!(keys.iter().any(|key| key == ours), "{ours} of {keys:?}");
    }
    bench.key("z", 6, cmd);
    bench.until("undo", |bench| !bench.title(&url).ends_with("|z"));
}

fn a_page_cannot_do_things_by_itself(bench: &mut Bench, server: &Server) {
    bench.events.borrow_mut().clear();
    let url = server.at("/tricks");
    bench.load(&url);
    bench.until_title(&url, "still here");
    let events = bench.events.borrow().clone();
    let outside = |event: &&SiteEvent| matches!(event, SiteEvent::Outside(_));
    assert_eq!(events.iter().find(outside), None, "no click, no browser");
}

fn a_click_opens_the_browser(bench: &mut Bench, server: &Server) {
    let url = server.at("/link");
    bench.load(&url);
    bench.until_ready(&url);
    bench.show(Some(&url));
    for (y, wanted) in [
        (100., "https://a.example/".to_string()),
        (400., server.at("/file")),
    ] {
        bench.events.borrow_mut().clear();
        bench.click(600., y);
        let wanted = SiteEvent::Outside(wanted);
        bench.until("browser", |bench| bench.events.borrow().contains(&wanted));
    }
    assert!(
        bench.state(&url).is_some_and(|state| state.is_good()),
        "the page stays"
    );
}

fn the_pool_keeps_what_is_on_the_screen(bench: &mut Bench, server: &Server) {
    let urls = (0..5)
        .map(|n| server.at(&format!("/{n}")))
        .collect::<Vec<_>>();
    bench.load(&urls[0]);
    bench.show(Some(&urls[0]));
    for url in &urls[1..] {
        bench.load(url);
        bench.until_ready(url);
    }
    let warm = urls.iter().map(|url| bench.state(url).is_some());
    let warm = warm.collect::<Vec<_>>();
    assert_eq!(warm, [true, false, false, true, true]);
    bench.show(None);
    bench.sites.update(&mut bench.cx, |sites, _| sites.hide());
}

/// A public page, without the network: WebKit takes the text and the address.
fn a_public_page_cannot_ask_this_mac(bench: &mut Bench, server: &Server, cache: &Path) {
    let main = MainThreadMarker::new().expect("the main thread");
    let rules = Rc::new(RefCell::new(None));
    let put = Rc::clone(&rules);
    shield::compile(&cache.join("shield"), main, move |rules| {
        *put.borrow_mut() = Some(rules.expect("the rules are valid"));
    });
    bench.until("rules", |_| rules.borrow().is_some());
    for host in ["127.0.0.1", "localhost", "[::1]", "10.0.0.1", "router"] {
        for guarded in [false, true] {
            // Without the rules, only this Mac answers.
            if !guarded && host != "127.0.0.1" {
                continue;
            }
            let html = format!(
                "<title>wait</title><script>const s = performance.now();
                fetch('http://{host}:{}/asked', {{mode: 'no-cors'}})
                .then(() => document.title = 'reached',
                      () => document.title = performance.now() - s < 2000 ? 'blocked' : 'late')
                </script>",
                server.port
            );
            // SAFETY: calls without conditions, on the main thread.
            let web = unsafe {
                let config = WKWebViewConfiguration::new(main);
                if guarded {
                    let rules = rules.borrow();
                    let rules = rules.as_ref().expect("the rules");
                    config.userContentController().addContentRuleList(rules);
                }
                let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(300., 300.));
                let web =
                    WKWebView::initWithFrame_configuration(WKWebView::alloc(main), frame, &config);
                let base = NSURL::URLWithString(&NSString::from_str("http://site.example/"));
                web.loadHTMLString_baseURL(&NSString::from_str(&html), base.as_deref());
                web
            };
            // SAFETY: a getter without conditions.
            let title = || unsafe { web.title() }.map(|title| title.to_string());
            bench.until("answer of the page", |_| {
                title().is_some_and(|title| !title.is_empty() && title != "wait")
            });
            let wanted = if guarded { "blocked" } else { "reached" };
            assert_eq!(title().as_deref(), Some(wanted), "{host}");
        }
    }
    assert_eq!(server.calls("/asked"), 1, "only the page without rules");
}

fn main() {
    // `cargo test -- --list` and filters ask every target.
    if std::env::args().any(|arg| arg == "--list") {
        return;
    }
    let cache = tempfile::tempdir().expect("a folder");
    let server = Server::start();
    let (allow, question) = std::sync::mpsc::channel::<()>();
    let mut bench = Bench::open(cache.path(), move || {
        // It ends when the user answered.
        let _ = question.recv();
    });
    no_page_waits_for_macos(&mut bench, &server, allow);
    let mut run = |name: &str, test: &dyn Fn(&mut Bench)| {
        let start = Instant::now();
        objc2::rc::autoreleasepool(|_| test(&mut bench));
        bench.assert_hidden();
        println!("ok {name} ({} ms)", start.elapsed().as_millis());
    };
    run("loads", &|b| a_site_loads_and_follows_the_panel(b, &server));
    run("fails", &|b| a_failure_says_why(b, &server));
    run("again", &|b| a_site_that_failed_gets_another_try(b));
    run("endless", &|b| an_endless_page_is_ready_too(b, &server));
    run("keys", &|b| our_keys_never_reach_the_page(b, &server));
    run("tricks", &|b| a_page_cannot_do_things_by_itself(b, &server));
    run("click", &|b| a_click_opens_the_browser(b, &server));
    run("pool", &|b| {
        the_pool_keeps_what_is_on_the_screen(b, &server)
    });
    run("shield", &|b| {
        a_public_page_cannot_ask_this_mac(b, &server, cache.path());
    });
    drop(cache);
    // Web views that live until the end must not outlast the window.
    std::process::exit(0);
}
