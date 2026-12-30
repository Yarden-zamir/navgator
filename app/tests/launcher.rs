//! The launcher on this Mac: real apps and files, and clips that are made up.
//! It shows no window, and writes one picture for each step.
//!
//! `NAVGATOR_SHOTS=<folder> cargo test -p navgator-app --test launcher`

use gpui::{px, size, AnyWindowHandle, Entity, VisualTestAppContext};
use navgator_app::{
    platform,
    shell::{Request, Shell},
};
use navgator_core::list::Row;
use navgator_local::world::Mac;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

const CONFIG: &str = r##"
[look]
theme = "neo-brutalism"
mode = "dark"
size = 17
[[sources]]
plugin = "launcher"
[[sources]]
plugin = "clipboard"
[[sources]]
plugin = "finder"
[[sources]]
plugin = "dev"
[[sources]]
plugin = "atuin"
[[sources]]
plugin = "system"
[[sources]]
plugin = "commands"
[[sources]]
plugin = "emoji"
[[sources]]
plugin = "calculator"
[[sources]]
plugin = "generator"
[[sources]]
plugin = "github"
show = ["mine"]
[[sources]]
plugin = "folders"
name = "code"
path = "~/Github/Yarden-zamir"
[plugins.finder]
enter = "paste"
"##;

struct Ui {
    cx: VisualTestAppContext,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    shots: PathBuf,
}

impl Ui {
    fn wait(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.cx.advance_clock(Duration::from_millis(20));
            self.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn search(&mut self, text: &str) -> f32 {
        let request = Request::Search(text.to_string());
        let begin = Instant::now();
        let shell = self.shell.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                shell.update(cx, |shell, cx| shell.request(request, window, cx));
            })
            .expect("the window is open");
        self.cx.run_until_parked();
        begin.elapsed().as_secs_f32() * 1000.
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window, keys);
        self.cx.run_until_parked();
    }

    fn shot(&mut self, name: &str) {
        let shell = self.shell.clone();
        let rows = self.cx.read(|cx| {
            let list = shell.read(cx).list.read(cx);
            let rows = list.view.rows.iter().take(14);
            let rows = rows.map(|row| match row {
                Row::Item(row) => {
                    let item = &list.catalog.entries[row.entry].item;
                    let parts = row.parts.iter().map(|&at| &list.catalog.entries[at].item);
                    let parts = parts.map(|item| format!("[{} {}]", item.kind, item.name));
                    let parts = parts.collect::<String>();
                    format!("{}{}:{} {parts}", "  ".repeat(row.depth), item.kind, item.name)
                }
                other => format!("{other:?}"),
            });
            rows.collect::<Vec<_>>()
        });
        println!("{name}\n  {}", rows.join("\n  "));
        let image = self.cx.capture_screenshot(self.window).expect("a picture");
        image.save(self.shots.join(format!("{name}.png"))).expect("saved");
    }
}

fn clips(user: &Path) {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.expect("after 1970").as_secs() as i64;
    let all = [
        ("com.google.Chrome", "https://github.com/zed-industries/gpui?utm_source=newsletter&utm_medium=email", 40),
        ("com.tinyspeck.slackmacgap", "Can you check why the tide chart is off by an hour after the clocks change? It is right in the API and wrong on the page.", 300),
        ("com.microsoft.VSCode", "fn high_tide(moon: Phase, coast: &Coast) -> Tide {\n    let pull = moon.pull();\n    coast.tides().max_by_key(|tide| tide.height * pull)\n}", 900),
        ("com.microsoft.VSCode", "#ff8800", 1500),
        ("com.google.Chrome", "{\"harbor\":\"Acorn Bay\",\"tides\":[{\"at\":\"06:12\",\"height\":2.4},{\"at\":\"18:40\",\"height\":2.1}],\"moon\":\"waxing\"}", 4000),
        ("com.apple.Terminal", "~/Github/Yarden-zamir/navgator/main/README.md", 9000),
        ("com.microsoft.Outlook", "ada@tides.example.com", 20000),
    ];
    let clips = all.iter().enumerate().map(|(at, (from, text, ago))| {
        serde_json::json!({ "id": format!("a{at}"), "at": now - ago, "from": from, "kept": at == 6, "body": { "text": text } })
    });
    let store =
        serde_json::json!({ "clips": clips.collect::<Vec<_>>(), "paused": true, "next": 9 });
    fs::create_dir_all(user.join("clipboard")).expect("a folder");
    fs::write(user.join("clipboard/clips.json"), store.to_string()).expect("written");
}

fn main() {
    let Some(shots) = std::env::var_os("NAVGATOR_SHOTS").map(PathBuf::from) else {
        return;
    };
    platform::stay_offscreen();
    fs::create_dir_all(&shots).expect("a folder for the pictures");
    let home = tempfile::tempdir().expect("a folder");
    std::env::set_var("NAVGATOR_HOME", home.path());
    fs::create_dir_all(home.path().join("config")).expect("a folder");
    fs::write(home.path().join("config/config.toml"), CONFIG).expect("written");
    clips(&home.path().join("user"));

    let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
    let host = navgator_local::start_with(Arc::new(Mac::new()));
    let settings = host.config();
    cx.update(|cx| {
        navgator_app::init(&settings, cx);
        platform::pictures::install(Arc::clone(host.world()), &home.path().join("cache"), cx);
    });
    let on = Arc::clone(&host);
    let window = cx
        .open_offscreen_window(size(px(1720.), px(1000.)), |window, cx| {
            navgator_app::open(on, window, cx)
        })
        .expect("the offscreen window opens");
    let shell = cx
        .update_window(window.into(), |root, _, cx| {
            let root = root.downcast::<gpui_component::Root>().expect("our root");
            navgator_app::shell(root.read(cx))
        })
        .expect("the window is open");
    let mut ui = Ui { cx, window: window.into(), shell, shots };
    let second = Duration::from_secs(1);
    let show = ui.shell.clone();
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            show.update(cx, |shell, cx| shell.request(Request::Show, window, cx));
        })
        .expect("the window is open");
    ui.wait(second * 14);
    ui.shot("1-start");
    let steps: &[(&str, &str, &[&str])] = &[
        ("2-project", "navgator", &[]),
        ("3-inside", "", &["alt-right"]),
        (
            "4-pulls",
            "navgator kind:repo",
            &["cmd-2", "right", "right", "right", "right", "down", "down"],
        ),
        ("5-agents", "kind:agent", &[]),
        ("6-inside", "launcher kind:worktree", &["down", "alt-right"]),
        ("7-lock", "lock", &[]),
        ("8-sum", "12 * 7 cm to inch", &[]),
        ("9-rocket", "rocket", &[]),
        ("10-password", "password", &[]),
        ("11-pull", "kind:pull", &[]),
        ("12-actions", "", &["cmd-k"]),
    ];
    for (name, text, keys) in steps {
        if !text.is_empty() {
            let time = ui.search(text);
            println!("{text}: {time:.1} ms for the first list");
            ui.wait(second * 3);
        }
        for key in *keys {
            ui.keys(key);
            ui.wait(second);
        }
        ui.wait(second);
        ui.shot(name);
    }
    ui.keys("escape");
    let show = ui.shell.clone();
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            show.update(cx, |shell, cx| {
                shell.command(navgator_core::command::Command::Presets, window, cx)
            });
        })
        .expect("the window is open");
    ui.wait(second);
    ui.shot("13-presets");
}
