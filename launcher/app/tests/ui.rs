//! End-to-end checks of the real app: demo projects, real key presses, real
//! rendering in an offscreen window. No test can show a window.
//!
//! `NAVGATOR_SHOTS=<folder> cargo test -p navgator-app --test ui` also writes
//! a screenshot of each step. With `NAVGATOR_GALLERY=<theme>` as well, it only
//! writes that theme in light and dark, at three sizes and three densities.
//! `NAVGATOR_SPEED=1` with `--release` measures it with 5,000 items instead.

mod demo;
mod gallery;
mod monkey;
mod speed;
mod steps;

use gpui::{
    point, px, size, AnyWindowHandle, Entity, Modifiers, ModifiersChangedEvent, Pixels, Size,
    VisualTestAppContext,
};
use navgator_core::{
    command::Command,
    config::FILE,
    host::Host,
    item::ItemId,
    list::Row,
    plugin::{Effect, Outcome, Sink, Step},
    remote::Reply,
    world::Place,
};
use navgator_panel::{
    list::Line,
    platform,
    shell::{Answer, Form, Menu, Overlay, PaneId, Request, Shell},
};
use std::{
    path::PathBuf,
    sync::{
        mpsc::{channel, Receiver},
        Arc, Mutex,
    },
    time::Duration,
};

const PAGE: Size<Pixels> = size(px(1280.), px(800.));

/// What was written down since the last look.
pub fn take<T>(list: &Mutex<Vec<T>>) -> Vec<T> {
    std::mem::take(&mut list.lock().unwrap())
}

pub fn end(sink: &Sink<Step>, outcome: Outcome) {
    sink.put(Step::Finished(outcome));
    sink.done(Ok(()));
}

pub struct Ui {
    pub cx: VisualTestAppContext,
    pub window: AnyWindowHandle,
    pub shell: Entity<Shell>,
    pub host: Arc<Host>,
    pub plugin: demo::Handle,
    shots: Option<PathBuf>,
    count: usize,
}

impl Ui {
    /// The app as each check gets it, after one that closed it.
    pub fn again(&mut self) {
        *self = Self::open(demo::CONFIG, PAGE);
    }

    pub fn open(config: &str, page: Size<Pixels>) -> Self {
        let (host, plugin) = demo::host(config);
        Self::on(host, plugin, page)
    }

    pub fn on(host: Arc<Host>, plugin: demo::Handle, page: Size<Pixels>) -> Self {
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        let settings = host.config();
        cx.update(|cx| navgator_panel::init(&settings, cx));
        let on = Arc::clone(&host);
        let window = cx
            .open_offscreen_window(page, |window, cx| navgator_panel::open(on, window, cx))
            .expect("the offscreen window opens");
        let shell = cx
            .update_window(window.into(), |root, _, cx| {
                let root = root.downcast::<gpui_component::Root>().expect("our root");
                navgator_panel::shell(root.read(cx))
            })
            .expect("the window is open");
        let shots = std::env::var_os("NAVGATOR_SHOTS").map(PathBuf::from);
        if let Some(shots) = &shots {
            std::fs::create_dir_all(shots).expect("a folder for the screenshots");
        }
        let mut ui = Self { cx, window: window.into(), shell, host, plugin, shots, count: 0 };
        ui.show();
        ui
    }

    pub fn with<R>(
        &mut self,
        work: impl FnOnce(&mut Shell, &mut gpui::Window, &mut gpui::Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                shell.update(cx, |shell, cx| work(shell, window, cx))
            })
            .expect("the window is open")
    }

    /// Let timers and answers arrive. The clock is simulated, so this takes no
    /// time; it is longer than every wait of the app but that of a message.
    pub fn settle(&mut self) {
        for _ in 0..6 {
            self.cx.advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
        }
    }

    pub fn wait(&mut self, time: Duration) {
        self.cx.advance_clock(time);
        self.cx.run_until_parked();
    }

    pub fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window, keys);
        self.settle();
    }

    pub fn text(&mut self, text: &str) {
        self.cx.simulate_input(self.window, text);
        self.settle();
    }

    pub fn command(&mut self, command: Command) {
        self.with(|shell, window, cx| shell.command(command, window, cx));
        self.settle();
    }

    /// Start the action with this id, as its key would.
    pub fn start(&mut self, id: &str) {
        self.with(|shell, window, cx| shell.start_named(&id.into(), window, cx));
        self.settle();
    }

    /// Start an action that takes its time. Its end is in the hand of the check.
    pub fn slow(&mut self) -> Sink<Step> {
        self.start("slow");
        self.ran();
        self.plugin.waiting.lock().unwrap().pop().expect("it runs")
    }

    pub fn end(&mut self, sink: &Sink<Step>, outcome: Outcome) {
        end(sink, outcome);
        self.settle();
    }

    /// Follow the message on the screen.
    pub fn read_toast(&mut self) {
        self.with(|shell, window, cx| shell.read_toast(window, cx));
        self.settle();
    }

    pub fn show(&mut self) {
        self.with(|shell, window, cx| shell.show(window, cx));
        self.settle();
    }

    pub fn hide(&mut self, reset: bool) {
        self.with(|shell, window, cx| shell.dismiss(reset, window, cx));
        self.settle();
    }

    pub fn request(&mut self, request: Request) {
        self.with(|shell, window, cx| shell.request(request, window, cx));
        self.settle();
    }

    /// The same for a shell that waits for the answer.
    pub fn ask(&mut self, request: impl FnOnce(Answer) -> Request) -> Receiver<Reply> {
        let (send, wait) = channel();
        let answer = move |reply| send.send(reply).expect("the check waits");
        self.request(request(Box::new(answer)));
        wait
    }

    /// Another program writes the config of the checks, with this at its end.
    pub fn config(&mut self, more: &str) {
        self.host.write_config(&format!("{}{more}", demo::CONFIG)).expect("valid");
        self.settle();
    }

    pub fn hold(&mut self, modifiers: Modifiers) {
        let event = ModifiersChangedEvent { modifiers, capslock: gpui::Capslock::default() };
        self.cx.simulate_event(self.window, event);
    }

    pub fn click(&mut self, x: f32, y: f32) {
        let at = point(px(x), px(y));
        self.cx.simulate_mouse_move(self.window, at, None, Modifiers::default());
        self.cx.simulate_click(self.window, at, Modifiers::default());
        self.settle();
    }

    /// Click the row of the list with this name.
    pub fn press(&mut self, name: &str, held: Modifiers) {
        let rows = self.rows();
        let row = rows.iter().position(|row| row.trim() == name);
        let row = row.unwrap_or_else(|| panic!("no {name} in {rows:?}"));
        let at = point(px(200.), px(36. + 4. + 24.5 * (row as f32 + 0.5)));
        self.cx.simulate_mouse_move(self.window, at, None, Modifiers::default());
        self.cx.simulate_click(self.window, at, held);
        self.settle();
    }

    pub fn form<R>(&mut self, read: impl FnOnce(&Form, &gpui::App) -> R) -> R {
        self.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Form(form)) => read(form, cx),
            _ => panic!("a form shows"),
        })
    }

    pub fn menu<R>(&mut self, read: impl FnOnce(&Menu, &mut gpui::App) -> R) -> R {
        self.with(|shell, _, cx| match &shell.overlay {
            Some(Overlay::Menu(menu)) => read(menu, cx),
            _ => panic!("a menu shows"),
        })
    }

    pub fn pane(&mut self) -> PaneId {
        self.with(|shell, _, _| shell.pane)
    }

    /// A tag, a note or a name is edited in its row.
    pub fn editing(&mut self) -> bool {
        self.with(|shell, _, cx| shell.list.read(cx).editing().is_some())
    }

    /// What Enter opens.
    pub fn target(&mut self) -> String {
        let name = self.with(|shell, _, _| shell.target.as_ref().map(|item| item.name.clone()));
        name.expect("something is selected")
    }

    /// The selected items, when they are several.
    pub fn many(&mut self) -> Vec<String> {
        self.with(|shell, _, _| shell.many.iter().map(|item| item.name.clone()).collect())
    }

    /// The actions that ran since the last look.
    pub fn ran(&self) -> Vec<String> {
        take(&self.plugin.ran)
    }

    pub fn tags(&self, id: &ItemId) -> Vec<String> {
        self.host.catalog().get(id).expect("it is there").item.tags.clone()
    }

    /// The names of the rows, with two spaces for each level.
    pub fn rows(&mut self) -> Vec<String> {
        self.with(|shell, _, cx| {
            let list = shell.list.read(cx);
            let lines = list.lines.iter().enumerate();
            let lines = lines.map(|(at, line)| match (line, list.row(at)) {
                (_, Some(Row::Item(row))) => {
                    let name = &list.catalog.entries[row.entry].item.name;
                    format!("{}{name}", "  ".repeat(row.depth))
                }
                (_, Some(Row::More { hidden, .. })) => format!("+{hidden} more"),
                (_, Some(Row::Title(title))) => format!("# {title}"),
                (Line::Choice(at), _) => list.choices[*at].row.label.to_string(),
                _ => "+ Add a source".to_string(),
            });
            lines.collect()
        })
    }

    /// The selected row, as `rows` has it.
    pub fn selected(&mut self) -> String {
        let at = self.with(|shell, _, cx| shell.list.read(cx).at);
        self.rows().get(at).cloned().unwrap_or_default()
    }

    pub fn query(&mut self) -> String {
        self.with(|shell, _, cx| shell.list.read(cx).search.read(cx).text())
    }

    pub fn above(&mut self) -> &'static str {
        self.with(|shell, _, _| match &shell.overlay {
            None => "nothing",
            Some(Overlay::Menu(menu)) if menu.acting.is_some() => "actions",
            Some(Overlay::Menu(_)) => "menu",
            Some(Overlay::Form(form)) if form.kinds.is_some() => "create",
            Some(Overlay::Themes(_)) => "themes",
            Some(Overlay::Form(_)) => "form",
            Some(Overlay::Confirm(question)) if question.flows.len() > 1 => "many",
            Some(Overlay::Confirm(_)) => "confirm",
            Some(Overlay::Progress(_)) => "progress",
            Some(Overlay::Problem(..)) => "problem",
            Some(Overlay::Keys) => "keys",
            Some(Overlay::Presets(_)) => "presets",
            Some(Overlay::Record(_)) => "record",
            Some(Overlay::Settings(_)) => "settings",
        })
    }

    pub fn toast(&mut self) -> String {
        self.with(|shell, _, _| {
            shell.toast.as_ref().map_or_else(String::new, |toast| toast.text.clone())
        })
    }

    pub fn visible(&mut self) -> bool {
        self.with(|shell, _, _| shell.visible)
    }

    /// Bring everything back to how the app opens.
    pub fn fresh(&mut self) {
        for entry in &self.host.catalog().entries {
            let id = &entry.item.id;
            if self.host.marked(id) != Default::default() {
                self.host.mark(id, |mark| *mark = Default::default()).expect("it saves");
            }
        }
        if self.host.world().read(Place::Config, FILE).ok().flatten().as_deref()
            != Some(demo::CONFIG)
        {
            self.config("");
        }
        // What a check left running shows in the footer.
        take(&self.plugin.waiting).iter().for_each(|sink| end(sink, Outcome::default()));
        self.hold(Modifiers::default());
        self.with(|shell, window, cx| {
            shell.overlay = None;
            shell.list.update(cx, |list, cx| list.cancel_edit(window, cx));
        });
        self.hide(true);
        self.show();
        self.ran();
        self.effects();
    }

    pub fn effects(&mut self) -> Vec<Effect> {
        platform::performed()
    }

    pub fn shot(&mut self, name: &str) {
        self.count += 1;
        let name = format!("{:02}-{name}", self.count);
        self.picture(&name);
    }

    pub fn image(&mut self) -> image::RgbaImage {
        self.with(|_, window, _| window.refresh());
        self.cx.run_until_parked();
        self.cx.capture_screenshot(self.window).expect("the app draws")
    }

    pub fn picture(&mut self, name: &str) {
        let Some(folder) = self.shots.clone() else {
            return;
        };
        // Fades follow the real clock.
        std::thread::sleep(Duration::from_millis(130));
        let image = self.image();
        image.save(folder.join(format!("{name}.png"))).expect("the screenshot is written");
    }
}

fn main() {
    // First of all: no test may touch the screen, the clipboard or a program.
    platform::stay_offscreen();
    if let Ok(theme) = std::env::var("NAVGATOR_GALLERY") {
        gallery::draw(&theme);
        // The offscreen platform keeps threads that never end.
        std::process::exit(0);
    }
    // The folders of this Mac, only to look at. Never put the pictures in the
    // repo. `NAVGATOR_HOME` keeps the files of the app apart.
    if std::env::var_os("NAVGATOR_REAL").is_some() {
        assert!(std::env::var_os("NAVGATOR_HOME").is_some(), "set NAVGATOR_HOME to a temp folder");
        match std::env::var_os("NAVGATOR_WAKE") {
            Some(_) => speed::wake(),
            None => speed::real(),
        }
        std::process::exit(0);
    }
    if std::env::var_os("NAVGATOR_SPEED").is_some() {
        steps::popup::speed();
        speed::measure(demo::many(5_000));
        std::process::exit(0);
    }
    if std::env::var_os("NAVGATOR_MONKEY").is_some() {
        monkey::run();
    }
    let mut ui = Ui::open(demo::CONFIG, PAGE);
    let wanted = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    let (mut count, mut failed) = (0, Vec::new());
    for (name, step) in steps::STEPS {
        if wanted.as_ref().is_some_and(|wanted| !name.contains(wanted)) {
            continue;
        }
        // One run shows everything that is wrong.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ui.fresh();
            step(&mut ui);
            ui.with(|_, window, _| {
                assert_eq!(window.viewport_size(), PAGE, "it stays offscreen");
            });
        }));
        if result.is_ok() {
            count += 1;
            println!("ok   {name}");
        } else {
            println!("FAIL {name}");
            failed.push(name);
            ui.again();
        }
    }
    println!("\n{count} UI checks passed, {} failed {failed:?}", failed.len());
    std::process::exit(i32::from(!failed.is_empty()));
}
