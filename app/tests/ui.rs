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
use navgator_app::{
    list::Line,
    platform,
    shell::{Overlay, Shell},
};
use navgator_core::{host::Host, list::Row, plugin::Effect};
use std::{path::PathBuf, sync::Arc, time::Duration};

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
    pub fn open(config: &str, page: Size<Pixels>) -> Self {
        let (host, plugin) = demo::host(config);
        Self::on(host, plugin, page)
    }

    pub fn on(host: Arc<Host>, plugin: demo::Handle, page: Size<Pixels>) -> Self {
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        let settings = host.config();
        cx.update(|cx| navgator_app::init(&settings, cx));
        let on = Arc::clone(&host);
        let window = cx
            .open_offscreen_window(page, |window, cx| navgator_app::open(on, window, cx))
            .expect("the offscreen window opens");
        let shell = cx
            .update_window(window.into(), |root, _, cx| {
                let root = root.downcast::<gpui_component::Root>().expect("our root");
                navgator_app::shell(root.read(cx))
            })
            .expect("the window is open");
        let shots = std::env::var_os("NAVGATOR_SHOTS").map(PathBuf::from);
        if let Some(shots) = &shots {
            std::fs::create_dir_all(shots).expect("a folder for the screenshots");
        }
        let mut ui = Self {
            cx,
            window: window.into(),
            shell,
            host,
            plugin,
            shots,
            count: 0,
        };
        ui.with(|shell, window, cx| shell.show(window, cx));
        ui.settle();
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

    pub fn hold(&mut self, modifiers: Modifiers) {
        let event = ModifiersChangedEvent {
            modifiers,
            capslock: gpui::Capslock::default(),
        };
        self.cx.simulate_event(self.window, event);
    }

    pub fn click(&mut self, x: f32, y: f32) {
        let at = point(px(x), px(y));
        self.cx
            .simulate_mouse_move(self.window, at, None, Modifiers::default());
        self.cx
            .simulate_click(self.window, at, Modifiers::default());
        self.settle();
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
            Some(Overlay::Menu(_)) => "menu",
            Some(Overlay::Actions(_)) => "actions",
            Some(Overlay::Create(_)) => "create",
            Some(Overlay::Themes(_)) => "themes",
            Some(Overlay::Form(_)) => "form",
            Some(Overlay::Confirm(..)) => "confirm",
            Some(Overlay::Many(_)) => "many",
            Some(Overlay::Progress(_)) => "progress",
            Some(Overlay::Batch(_)) => "batch",
            Some(Overlay::Problem(..)) => "problem",
            Some(Overlay::Keys(_)) => "keys",
            Some(Overlay::Settings(_)) => "settings",
        })
    }

    pub fn toast(&mut self) -> String {
        self.with(|shell, _, _| {
            shell
                .toast
                .as_ref()
                .map_or_else(String::new, |toast| toast.text.clone())
        })
    }

    pub fn visible(&mut self) -> bool {
        self.with(|shell, _, _| shell.visible)
    }

    /// Bring the panel back to how it opens.
    pub fn fresh(&mut self) {
        // What a check opened moved up in the list.
        let catalog = self.host.catalog();
        for entry in &catalog.entries {
            if self.host.marked(&entry.item.id).opened.is_some() {
                self.host
                    .mark(&entry.item.id, |mark| mark.opened = None)
                    .expect("it saves");
            }
        }
        self.plugin.ran.lock().unwrap().clear();
        self.hold(Modifiers::default());
        self.with(|shell, window, cx| {
            shell.overlay = None;
            shell
                .list
                .update(cx, |list, cx| list.cancel_edit(window, cx));
            shell.dismiss(true, window, cx);
        });
        self.settle();
        self.with(|shell, window, cx| shell.show(window, cx));
        self.settle();
        platform::performed();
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
        self.cx
            .capture_screenshot(self.window)
            .expect("the app draws")
    }

    pub fn picture(&mut self, name: &str) {
        let Some(folder) = self.shots.clone() else {
            return;
        };
        // Fades follow the real clock.
        std::thread::sleep(Duration::from_millis(130));
        self.with(|_, window, _| window.refresh());
        self.cx.run_until_parked();
        let image = self
            .cx
            .capture_screenshot(self.window)
            .expect("the app draws");
        image
            .save(folder.join(format!("{name}.png")))
            .expect("the screenshot is written");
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
        assert!(
            std::env::var_os("NAVGATOR_HOME").is_some(),
            "set NAVGATOR_HOME to a temp folder"
        );
        speed::real();
        std::process::exit(0);
    }
    if std::env::var_os("NAVGATOR_SPEED").is_some() {
        speed::measure(demo::many(5_000));
        std::process::exit(0);
    }
    if std::env::var_os("NAVGATOR_MONKEY").is_some() {
        monkey::run();
    }
    let page = size(px(1280.), px(800.));
    let mut ui = Ui::open(demo::CONFIG, page);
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
                assert_eq!(window.viewport_size(), page, "it stays offscreen");
            });
        }));
        if result.is_ok() {
            count += 1;
            println!("ok   {name}");
        } else {
            println!("FAIL {name}");
            failed.push(name);
            ui = Ui::open(demo::CONFIG, page);
        }
    }
    println!(
        "\n{count} UI checks passed, {} failed {failed:?}",
        failed.len()
    );
    std::process::exit(i32::from(!failed.is_empty()));
}
