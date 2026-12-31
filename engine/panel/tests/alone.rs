//! The engine without navgator: another product with one plugin, and one with
//! none. Nothing here may come from the launcher. No test can show a window.

use gpui::{px, size, AnyWindowHandle, Entity, VisualTestAppContext};
use navgator_core::{
    config::FILE,
    doc::{Block, Doc},
    host::Host,
    item::{Item, ItemId},
    list::Row,
    memory::Memory,
    plugin::{
        Action, Batch, Field, FieldKind, Info, Kind, Outcome, Plugin, Reading, Scan, Sink, Step,
        Tab, Values,
    },
    product::Product,
    world::Place,
};
use navgator_panel::{
    platform,
    shell::{Overlay, Shell},
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

const HARBOR: Product = Product {
    name: "Harbor",
    id: "harbor",
    about: "every boat, one key away",
    defaults: "[[sources]]\nplugin = \"boats\"\n[[rules]]\nwhen = \"is:sunk\"\nhide = true\n",
    takes: "the name or the number of a boat",
    ..Product::BARE
};

/// What it did, in order.
type Log = Arc<Mutex<Vec<String>>>;

struct Boats(Log);

impl Plugin for Boats {
    fn info(&self) -> Info {
        Info {
            id: "boats".to_string(),
            name: "Boats".to_string(),
            source: Some(serde_json::json!({ "type": "object" })),
            kinds: vec![Kind::new("boat", "Boat", "B").picture("B")],
            names: vec!["skipper".to_string()],
            ..Info::default()
        }
    }

    fn scan(&self, _: &Scan, sink: Sink<Batch>) {
        let boat = |name: &str, skipper: &str, flag: &str| {
            let mut boat = Item::new(ItemId::new(format!("boat:{name}")), "boat", name);
            boat.facts.insert("skipper".to_string(), skipper.to_string());
            boat.flags.extend((!flag.is_empty()).then(|| flag.to_string()));
            boat
        };
        let boats =
            [boat("Kittiwake", "maren", ""), boat("Dunlin", "olav", ""), boat("Auk", "", "sunk")];
        sink.put(Batch::Put(boats.to_vec()));
        sink.put(Batch::Complete);
        sink.done(Ok(()));
    }

    fn tabs(&self, _: &Item) -> Vec<Tab> {
        vec![Tab::new("log", "Log", "L")]
    }

    fn preview(&self, item: &Item, _: &str, sink: Sink<Doc>) {
        self.0.lock().unwrap().push(format!("preview {}", item.name));
        sink.put(Doc::of([Block::Title { text: item.name.clone() }]));
        sink.done(Ok(()));
    }

    fn actions(&self, _: &Item) -> Vec<Action> {
        vec![Action::new("sail", "Set sail", "S").rank(100)]
    }

    fn creators(&self, _: Option<&Item>) -> Vec<Action> {
        let number = Field::new("number", "Number", FieldKind::Text).takes(["number"]);
        let name = Field::new("name", "Name", FieldKind::Text).takes([Reading::NAME]);
        vec![
            Action::new("build", "Build", "").fields([name]),
            Action::new("charter", "Charter", "").fields([number]),
        ]
    }

    fn reads(&self, text: &str) -> Option<Reading> {
        text.parse::<u32>().ok().map(|_| Reading::new(Some("Number"), &["number"]))
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        let name = item.map_or("", |item| &item.name);
        self.0.lock().unwrap().push(format!("{action} {name}"));
        sink.finish(Ok(Outcome::default()));
    }
}

struct Ui {
    cx: VisualTestAppContext,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    host: Arc<Host>,
}

impl Ui {
    fn open(product: &'static Product, config: &str, plugins: Vec<Arc<dyn Plugin>>) -> Self {
        let world = Memory::new(|job| job()).of(product).with(Place::Config, FILE, config);
        let host = Host::start(Arc::new(world), plugins);
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        let (settings, on) = (host.config(), Arc::clone(&host));
        cx.update(|cx| navgator_panel::init(&settings, cx));
        let page = size(px(1000.), px(640.));
        let window = cx
            .open_offscreen_window(page, |window, cx| navgator_panel::open(on, window, cx))
            .expect("the offscreen window opens");
        let shell = window.read_with(&cx, |root, _| navgator_panel::shell(root));
        let mut ui = Self { cx, window: window.into(), shell: shell.expect("it is open"), host };
        ui.with(|shell, window, cx| shell.show(window, cx));
        ui
    }

    fn with<R>(
        &mut self,
        work: impl FnOnce(&mut Shell, &mut gpui::Window, &mut gpui::Context<Shell>) -> R,
    ) -> R {
        let shell = self.shell.clone();
        let update = |_, window: &mut gpui::Window, cx: &mut gpui::App| {
            shell.update(cx, |shell, cx| work(shell, window, cx))
        };
        let result = self.cx.update_window(self.window, update).expect("the window is open");
        for _ in 0..6 {
            self.cx.advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
        }
        result
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window, keys);
        self.with(|_, _, _| ());
    }

    fn text(&mut self, text: &str) {
        self.cx.simulate_input(self.window, text);
        self.with(|_, _, _| ());
    }

    fn rows(&mut self) -> Vec<String> {
        self.with(|shell, _, cx| {
            let list = shell.list.read(cx);
            let rows = (0..list.lines.len()).filter_map(|at| match list.row(at) {
                Some(Row::Item(row)) => Some(list.catalog.entries[row.entry].item.name.clone()),
                _ => None,
            });
            rows.collect()
        })
    }

    fn draws(&mut self) {
        self.with(|_, window, _| window.refresh());
        self.cx.capture_screenshot(self.window).expect("it draws");
    }
}

// spec: docs/specs/engine.md#3
// spec: docs/specs/plugins.md#11
fn another_product_finds_shows_and_does_its_own() {
    let log = Log::default();
    let mut ui = Ui::open(&HARBOR, "", vec![Arc::new(Boats(Arc::clone(&log)))]);
    let mut rows = ui.rows();
    rows.sort();
    assert_eq!(rows, ["Dunlin", "Kittiwake"], "its defaults count, also its rules");
    ui.text("kitwa");
    assert_eq!(ui.rows(), ["Kittiwake"], "letters in order find a name");
    ui.keys("cmd-a");
    ui.text("olav");
    assert_eq!(ui.rows(), ["Dunlin"], "a fact can be a name too");
    ui.draws();
    assert!(log.lock().unwrap().iter().any(|line| line == "preview Dunlin"));
    ui.keys("enter");
    assert_eq!(log.lock().unwrap().last().map(String::as_str), Some("sail Dunlin"));
}

// spec: docs/specs/engine.md#3
fn its_plugin_says_what_a_text_is() {
    let mut ui = Ui::open(&HARBOR, "", vec![Arc::new(Boats(Log::default()))]);
    ui.with(|shell, window, cx| {
        shell.command(navgator_core::command::Command::Create, window, cx);
    });
    let mut chosen = |text: &str| {
        ui.keys("cmd-a");
        ui.text(text);
        ui.draws();
        ui.with(|shell, _, _| match &shell.overlay {
            Some(Overlay::Form(form)) => form.job.action.id.clone(),
            _ => panic!("the sheet shows"),
        })
    };
    assert_eq!(chosen("Petrel"), "build");
    assert_eq!(chosen("42"), "charter");
}

// spec: docs/specs/engine.md#4
fn without_a_plugin_it_opens_and_says_where_to_look() {
    let mut ui = Ui::open(&Product::BARE, "", Vec::new());
    assert!(ui.rows().is_empty() && ui.host.catalog().sources.is_empty());
    ui.draws();
    ui.text("anything");
    ui.draws();
    ui.keys("escape");
    ui.with(|shell, window, cx| {
        shell.command(navgator_core::command::Command::Settings, window, cx);
    });
    ui.draws();
    assert!(ui.with(|shell, _, _| matches!(shell.overlay, Some(Overlay::Settings(_)))));
}

fn main() {
    // First of all: no test may touch the screen, the clipboard or a program.
    platform::stay_offscreen();
    another_product_finds_shows_and_does_its_own();
    its_plugin_says_what_a_text_is();
    without_a_plugin_it_opens_and_says_where_to_look();
    println!("3 checks of the engine alone passed");
    // The offscreen platform keeps threads that never end.
    std::process::exit(0);
}
