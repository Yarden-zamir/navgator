//! End-to-end checks of the real app: demo projects, real key presses, real
//! rendering in an offscreen window. No test can show a window.
//!
//! A check is a walk. Each of its steps is what the user does, and what is there
//! after it: `("down cmd-k 'remove' enter", "above=confirm ran=")`. `Ui::keys`
//! reads the first half, `Ui::tell` the second.
//!
//! `NAVGATOR_SHOTS=<folder> cargo test -p navgator-app --test ui` also writes
//! the pictures. With `NAVGATOR_GALLERY=<theme>` as well, it only writes that
//! theme in light and dark, at three sizes and three densities.
//! `NAVGATOR_SPEED=1` with `--release` measures it with 5,000 items instead.

#[path = "../../../engine/core/tests/dice/mod.rs"]
mod dice;
mod gallery;
mod monkey;
mod speed;
mod tell;
mod walks;
#[path = "../../../engine/panel/tests/window/mod.rs"]
mod window;
mod world;

use gpui::{point, px, size, Modifiers, ModifiersChangedEvent, MouseButton, Pixels, Point, Size};
use navgator_core::{
    command::Command,
    config::FILE,
    host::Host,
    item::ItemId,
    plugin::{Outcome, Sink, Step},
    problem::Problem,
    remote::Reply,
    world::Place,
};
use navgator_demo::id;
use navgator_panel::{
    platform,
    shell::{Did, Filled, Request, Section, Shell},
};
use std::{
    ops::{Deref, DerefMut},
    panic::{catch_unwind, AssertUnwindSafe},
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, Receiver},
        Arc,
    },
    time::Duration,
};
use window::Window;
use world::{Handle, Kind};

const PAGE: Size<Pixels> = size(px(1280.), px(800.));
const ROW: f32 = 24.5;

/// The app with the made-up projects.
pub struct Ui {
    panel: Window,
    kind: Kind,
    page: Size<Pixels>,
    /// The config as it was when the app opened.
    config: String,
    pub hands: Handle,
    /// The shells that wait for an answer.
    asked: Vec<Receiver<Reply>>,
}

impl Deref for Ui {
    type Target = Window;

    fn deref(&self) -> &Window {
        &self.panel
    }
}

impl DerefMut for Ui {
    fn deref_mut(&mut self) -> &mut Window {
        &mut self.panel
    }
}

/// The words of a line. What stands in '…' is one, and a ` in it is a '.
fn words(line: &str) -> Vec<&str> {
    let mut quoted = false;
    let ends = |letter: char| {
        quoted ^= letter == '\'';
        letter.is_whitespace() && !quoted
    };
    line.split(ends).filter(|word| !word.is_empty()).collect()
}

fn shots() -> Option<PathBuf> {
    std::env::var_os("NAVGATOR_SHOTS").map(PathBuf::from)
}

fn place(text: &str) -> Point<Pixels> {
    let (x, y) = text.split_once(',').expect("x,y");
    point(px(x.parse().expect("x")), px(y.parse().expect("y")))
}

impl Ui {
    pub fn open(kind: Kind, config: &str, page: Size<Pixels>) -> Self {
        let (host, hands) = world::open(kind, config, |job| job());
        Self::on(host, hands, kind, config, page)
    }

    pub fn on(
        host: Arc<Host>,
        hands: Handle,
        kind: Kind,
        config: &str,
        page: Size<Pixels>,
    ) -> Self {
        let (world, draws) = (Arc::clone(host.world()), kind == Kind::Looks);
        let panel = Window::open(host, page, |cx| {
            if draws {
                platform::pictures::install(world, &world::folder(), cx);
            }
        });
        Self { panel, kind, page, config: config.to_string(), hands, asked: Vec::new() }
    }

    /// The same app once more, as it opens.
    pub fn again(&mut self) {
        *self = Self::open(self.kind, &self.config.clone(), self.page);
    }

    /// Do each step, and look whether all is there that should be. One run says
    /// everything that is not.
    pub fn walk(&mut self, steps: &[(&str, &str)]) {
        let mut wrong = Vec::new();
        for (keys, wishes) in steps {
            self.keys(keys);
            let missed = words(wishes).into_iter().filter_map(|wish| self.misses(wish));
            wrong.extend(missed.map(|wish| format!("{keys}\n    {wish}")));
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    /// What is there in place of it. `=` is all of it, or one name of a list, `^`
    /// its start, `~` a part, and `!` what it does not have.
    fn misses(&mut self, wish: &str) -> Option<String> {
        let at = wish.find(['=', '~', '^', '!']).expect("a wish has a sign");
        let (word, value) = (&wish[..at], wish[at + 1..].trim_matches('\''));
        let now = self.tell(word);
        let among = matches!(word, "has" | "shows") && now.split(", ").any(|one| one == value);
        let holds = match (&wish[at..=at], word) {
            ("=", "has" | "shows") => among,
            ("!", "has" | "shows") => !among,
            ("=", _) => now == value,
            ("~", _) => now.contains(value),
            ("^", _) => now.starts_with(value),
            _ => !now.contains(value),
        };
        (!holds).then(|| format!("{wish}, but it is {now:?}"))
    }

    /// What the user does: a key, a text in '…' or something with a name, such as
    /// `press:lantern`.
    pub fn keys(&mut self, line: &str) {
        let is_key = |word: &str| !word.starts_with('\'') && !word.contains(':');
        for part in words(line).chunk_by(|one, next| is_key(one) && is_key(next)) {
            if is_key(part[0]) {
                self.panel.keys(&part.join(" "));
            } else if let Some(text) = part[0].strip_prefix('\'') {
                self.panel.text(&text.trim_end_matches('\'').replace('`', "'"));
            } else {
                let (verb, what) = part[0].split_once(':').expect("a name");
                self.act(verb, what.trim_matches('\''));
                if verb != "shot" {
                    self.settle();
                }
            }
        }
    }

    fn act(&mut self, verb: &str, what: &str) {
        let (none, left, right) = (Modifiers::default(), MouseButton::Left, MouseButton::Right);
        match verb {
            "shot" => self.picture(what),
            "wait" => self.wait(Duration::from_millis(what.parse().expect("milliseconds"))),
            "fresh" => self.fresh(),
            "size" => {
                let at = place(what);
                self.page = size(at.x, at.y);
                self.again();
            }
            // The mouse, at a place or on the row of a name.
            "point" => self.mouse(place(what), None, none),
            "click" => self.mouse(place(what), Some(left), none),
            // So fast that it is too much.
            "poke" => (0..5).for_each(|_| {
                let window = self.window;
                self.cx.simulate_click(window, place(what), none);
            }),
            "right" => self.mouse(place(what), Some(right), none),
            "press" | "press-shift" | "press-cmd" | "press-right" => {
                let at = self.row(what);
                let (button, held) = match verb {
                    "press-shift" => (left, Modifiers::shift()),
                    "press-cmd" => (left, Modifiers::command()),
                    "press-right" => (right, none),
                    _ => (left, none),
                };
                self.mouse(at, Some(button), held);
            }
            "hold" => self.hold(match what {
                "cmd" => Modifiers::command(),
                "alt" => Modifiers::alt(),
                "shift" => Modifiers::shift(),
                _ => none,
            }),
            // The panel and its actions, as another key or program asks for them.
            "do" => self.command(Command::named(what).expect("a command")),
            "start" => self.shell(|shell, window, cx| shell.start_named(&what.into(), window, cx)),
            "hide" => self.shell(|shell, window, cx| shell.dismiss(what == "reset", window, cx)),
            "show" => self.show(),
            "blur" => self.shell(Shell::blurred),
            "read" => self.shell(Shell::read_toast),
            "stop" => self.shell(Shell::stop_shown),
            "search" => self.shell(|shell, window, cx| shell.set_search(what, window, cx)),
            "request" => self.request(Request::Search(what.to_string())),
            "actions" => self.request(Request::Actions(Some(what.to_string()))),
            "pick" => self.ask(|answer| Request::Pick { text: what.to_string(), answer }),
            "open" => self.ask(|answer| Request::Open { id: ItemId::new(what), answer }),
            "make" => {
                let (text, near) = what.split_once(" in ").expect("a text and a folder");
                let (text, near) = (text.to_string(), Some(near.to_string()));
                self.ask(|answer| Request::Make { text, near, answer });
            }
            "quit" => self.request(Request::Quit),
            "want" => {
                let id = id(what);
                self.shell(|shell, _, cx| {
                    shell.list.update(cx, |list, cx| {
                        list.want(id, cx);
                        list.choose_one(cx);
                    });
                });
            }
            // What others do: the plugin, the disk and the clock.
            "config" => self.host.write_config(&format!("{}{what}\n", self.config)).expect("valid"),
            "mark-hidden" => self.host.mark(&id(what), |mark| mark.hidden = Some(true)).unwrap(),
            "scripts" => self.scripts(what),
            // Another program writes `new` in place of `old`, and the app hears of it.
            "theirs" => {
                let (old, new) = what.split_once('>').expect("old>new");
                let text = self.host.world().read(Place::Config, FILE).expect("readable");
                let text = text.expect("a config");
                assert!(text.contains(old), "{old} in {text}");
                self.theirs(&text.replacen(old, new, 1));
            }
            // A mistake in it comes as a message.
            "hear" => drop(self.host.reload_config()),
            "renew" => self.host.renew(),
            "trouble" => {
                let trouble = (!what.is_empty()).then(|| Problem::new(what));
                self.hands.lock().trouble = trouble;
            }
            "spoil" => self.host.world().write(Place::User, what, "{").expect("it writes"),
            "again" => self.again(),
            "clock" => self.hands.lock().clock = what.parse().expect("seconds"),
            "finish" => self.end(what, |sink| sink.finish(Ok(Outcome::default()))),
            "ready" => self.end(what, |sink| sink.finish(Ok(ready()))),
            "fail" => self.end("", |sink| sink.done(Err(Problem::new(what)))),
            // The settings.
            "section" => self.section(what),
            "go" => self.go(what),
            "field" => {
                let to = |ui: &mut Self| ui.tell("field") == what;
                self.until_key("tab", to);
            }
            // One of the suggestions, by its name.
            "choose" => {
                let editor = self.editor().expect("a form");
                let at = self.with(|_, _, cx| {
                    let all = &editor.read(cx).fields.suggestions.all;
                    all.iter().position(|one| one.label == what)
                });
                let at = at.unwrap_or_else(|| panic!("no {what} in {}", self.tell("offers")));
                self.panel.keys(&["down"; 40][..=at].join(" "));
                self.panel.keys("enter");
            }
            "drop-part" => {
                let editor = self.editor().expect("a form");
                self.with(|_, window, cx| {
                    editor.update(cx, |editor, cx| editor.did(Did::Drop(0, 0), window, cx));
                });
            }
            // The previews.
            "tab" => {
                let to = |ui: &mut Self| ui.tell("tab") == what;
                self.until_key("cmd-shift-]", to);
            }
            "kind" => {
                let to = |ui: &mut Self| ui.tell("kind") == what;
                self.until_key("ctrl-tab", to);
            }
            "to" => self.keys(&format!("cmd-1 cmd-a backspace '{what}'")),
            "site" => walks::serve(self, what),
            "stranger" => self.hands.lock().stranger = Some(world::server()),
            "remember" => self.keys(&format!("config:'[preview]\nremember = \"{what}\"'")),
            "answer" => walks::answer(self, what),
            "until" => self.until(what),
            "pump" => self.pump(Duration::from_millis(what.parse().expect("milliseconds"))),
            _ => panic!("nobody can {verb}"),
        }
    }

    pub fn theirs(&mut self, config: &str) {
        self.host.world().write(Place::Config, FILE, config).expect("it writes");
    }

    fn until_key(&mut self, key: &str, done: impl Fn(&mut Self) -> bool) {
        for _ in 0..40 {
            if done(self) {
                return;
            }
            self.panel.keys(key);
        }
        panic!("{key} leads nowhere: {} {}", self.tell("tabs"), self.tell("field"));
    }

    /// Walk to a row of the settings with the arrows, as the user does.
    fn go(&mut self, key: &str) {
        for step in ["down", "up"] {
            let mut before = None;
            while self.tell("row") != key && before.as_ref() != Some(&self.tell("row")) {
                before = Some(self.tell("row"));
                let window = self.window;
                self.cx.simulate_keystrokes(window, step);
            }
        }
        assert_eq!(self.tell("row"), key, "there is such a row");
    }

    pub fn section(&mut self, name: &str) {
        let mut all = Section::ALL.into_iter();
        let section = all.find(|one| one.title().to_lowercase() == name).expect("a section");
        self.shell(|shell, window, cx| shell.open_settings(section, window, cx));
    }

    /// Do something with the shell, and let it come to its end.
    pub fn shell(
        &mut self,
        work: impl FnOnce(&mut Shell, &mut gpui::Window, &mut gpui::Context<Shell>),
    ) {
        self.with(work);
        self.settle();
    }

    pub fn wait(&mut self, time: Duration) {
        self.cx.advance_clock(time);
        self.cx.run_until_parked();
    }

    pub fn request(&mut self, request: Request) {
        self.shell(|shell, window, cx| shell.request(request, window, cx));
    }

    fn ask(&mut self, request: impl FnOnce(navgator_panel::shell::Answer) -> Request) {
        let (send, wait) = channel();
        // A shell that is gone hears nothing.
        self.request(request(Box::new(move |reply| drop(send.send(reply)))));
        self.asked.push(wait);
    }

    /// The scripts that the files of each project have now. Somebody looks.
    fn scripts(&mut self, all: &str) {
        let all = all.split(',').filter(|one| !one.is_empty()).map(str::to_string);
        self.hands.lock().scripts = all.collect();
        let item = self.with(|shell, _, _| shell.target.clone());
        item.into_iter().for_each(|item| self.host.learn(&item));
    }

    /// The run that waited longest comes to its end, or `all`.
    fn end(&mut self, what: &str, end: impl Fn(Sink<Step>)) {
        loop {
            let first = self.hands.lock().waiting.pop_front();
            let Some(sink) = first else {
                return assert_eq!(what, "all", "a run waits");
            };
            end(sink);
            self.settle();
            if what != "all" {
                return;
            }
        }
    }

    pub fn hold(&mut self, modifiers: Modifiers) {
        let event = ModifiersChangedEvent { modifiers, capslock: gpui::Capslock::default() };
        self.panel.cx.simulate_event(self.panel.window, event);
    }

    /// The middle of the row with this name.
    fn row(&mut self, name: &str) -> Point<Pixels> {
        let rows = self.rows();
        let row = rows.iter().position(|row| row.trim() == name);
        let row = row.unwrap_or_else(|| panic!("no {name} in {rows:?}"));
        point(px(200.), px(40. + ROW * (row as f32 + 0.5)))
    }

    pub fn mouse(&mut self, at: Point<Pixels>, button: Option<MouseButton>, held: Modifiers) {
        let (cx, window, none) = (&mut self.panel.cx, self.panel.window, Modifiers::default());
        if button != Some(MouseButton::Right) {
            cx.simulate_mouse_move(window, at, None, none);
        }
        if let Some(button) = button {
            cx.simulate_mouse_down(window, at, button, held);
            if button == MouseButton::Left {
                cx.simulate_mouse_up(window, at, button, held);
            }
        }
        self.settle();
    }

    /// Take what is at the first place to the others. `over` looks at it before
    /// it is dropped.
    pub fn drag(&mut self, way: &[Point<Pixels>], over: impl FnOnce(&mut Self)) {
        let (window, none, left) = (self.window, Modifiers::default(), MouseButton::Left);
        self.cx.simulate_mouse_move(window, way[0], None, none);
        self.cx.simulate_mouse_down(window, way[0], left, none);
        for at in &way[1..] {
            self.cx.simulate_mouse_move(window, *at, left, none);
            self.cx.run_until_parked();
        }
        over(self);
        self.cx.simulate_mouse_up(window, way[way.len() - 1], left, none);
        self.settle();
    }

    /// Bring everything back to how the app opens.
    pub fn fresh(&mut self) {
        for entry in &self.host.catalog().entries {
            let id = &entry.item.id;
            if self.host.marked(id) != Default::default() {
                self.host.mark(id, |mark| *mark = Default::default()).expect("it saves");
            }
        }
        if self.tell("file") != "same" {
            self.host.write_config(&self.config).expect("valid");
            self.settle();
        }
        // What a check left running shows in the footer.
        let waiting = std::mem::take(&mut *self.hands.lock()).waiting;
        waiting.into_iter().for_each(|sink| sink.finish(Ok(Outcome::default())));
        self.hold(Modifiers::default());
        self.with(|shell, window, cx| {
            (shell.overlay, shell.toast) = (None, None);
            shell.list.update(cx, |list, cx| list.cancel_edit(window, cx));
            shell.dismiss(true, window, cx);
        });
        self.settle();
        self.show();
        self.hands.lock().ran.clear();
        platform::performed();
    }

    pub fn picture(&mut self, name: &str) {
        let Some(folder) = shots() else { return };
        // Fades follow the real clock.
        std::thread::sleep(Duration::from_millis(130));
        save(&self.image(), &folder, name);
    }
}

pub fn save(image: &image::RgbaImage, folder: &Path, name: &str) {
    std::fs::create_dir_all(folder).expect("a folder for the pictures");
    image.save(folder.join(format!("{name}.png"))).expect("the picture is written");
}

pub fn ready() -> Outcome {
    Outcome::say("The worktree is ready").select(id("acorn/lantern/dark-paper"))
}

fn main() {
    // First of all: no test may touch the screen, the clipboard or a program.
    platform::stay_offscreen();
    let asks = |name: &str| std::env::var_os(name).is_some();
    let failed = if let Ok(theme) = std::env::var("NAVGATOR_GALLERY") {
        gallery::draw(&theme);
        0
    } else if asks("NAVGATOR_REAL") || asks("NAVGATOR_SPEED") {
        speed::run();
        0
    } else if asks("NAVGATOR_MONKEY") {
        monkey::check(&mut Ui::open(Kind::Demo, world::CONFIG, PAGE));
        0
    } else {
        check()
    };
    // The offscreen platform keeps threads that never end.
    std::process::exit(i32::from(failed > 0));
}

fn check() -> usize {
    let mut ui = Ui::open(Kind::Demo, world::CONFIG, PAGE);
    let wanted = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    let (mut count, mut failed) = (0, Vec::new());
    for check in walks::ALL.iter().copied().flatten() {
        let name = check.name();
        if wanted.as_ref().is_some_and(|wanted| !name.contains(wanted)) {
            continue;
        }
        // One run shows everything that is wrong.
        let result = catch_unwind(AssertUnwindSafe(|| check.run(&mut ui)));
        println!("{} {name}", if result.is_ok() { "ok  " } else { "FAIL" });
        count += 1;
        if result.is_err() {
            failed.push(name);
        }
        if result.is_err() || ui.page != PAGE {
            ui.page = PAGE;
            ui.again();
        }
    }
    println!("\n{} UI checks passed, {} failed {failed:?}", count - failed.len(), failed.len());
    failed.len()
}
