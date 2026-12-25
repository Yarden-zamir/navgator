//! End-to-end checks of the real panel: a demo workspace on disk, real key
//! presses, real rendering in an offscreen window.
//!
//! `NAVGATOR_SHOTS=<folder> cargo test -p navgator-app --test ui` also writes
//! an uncompressed screenshot of each step.

use gpui::{prelude::*, px, size, AnyWindowHandle, Entity, VisualTestAppContext};
use gpui_component::Root;
use navgator::{
    engine::Engine,
    model::{AppTheme, SortMode},
};
use navgator_app::{
    navigator::{Focus, Navigator, Overlay, Request, TargetAction},
    schema::Seg,
    theme::Palette,
    view,
};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};

struct Demo {
    root: PathBuf,
}

impl Demo {
    /// Repos with invented names, so screenshots show nothing private.
    fn create() -> Self {
        let root = std::env::temp_dir().join(format!("navgator-ui-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let demo = Self {
            root: fs::canonicalize(std::env::temp_dir())
                .expect("the temp folder exists")
                .join(root.file_name().expect("a folder name")),
        };
        demo.environment();
        for (name, tags) in [
            ("tidepool", "\"lang/rust\", \"org/reef\""),
            ("kelp-forest", "\"lang/python\""),
            ("lighthouse", "\"lang/typescript\", \"org/harbor\""),
            ("driftwood", "\"lang/go\""),
            ("coral-cli", "\"lang/rust\""),
            ("harbor-notes", "\"docs\""),
            ("sandbar", ""),
            ("moonjelly", "\"lang/swift\""),
        ] {
            demo.project(name, tags);
        }
        demo.container(
            "mangrove",
            &["feat/root-system", "fix/low-tide", "docs/map"],
        );
        demo.write("config.toml", &demo.config());
        demo.stub_gh();
        demo
    }

    /// Point every tool at the demo folder. Runs before any thread starts.
    fn environment(&self) {
        let path = std::env::var("PATH").unwrap_or_default();
        for (name, value) in [
            ("HOME", self.root.clone()),
            ("XDG_CONFIG_HOME", self.root.join(".config")),
            ("XDG_STATE_HOME", self.root.join(".state")),
            ("XDG_CACHE_HOME", self.root.join(".cache")),
            ("NAVGATOR_CONFIG", self.root.join("config.toml")),
            ("GIT_CONFIG_GLOBAL", PathBuf::from("/dev/null")),
            ("GIT_CONFIG_NOSYSTEM", PathBuf::from("1")),
        ] {
            std::env::set_var(name, value);
        }
        for (name, value) in [("NAME", "Demo"), ("EMAIL", "demo@example.com")] {
            std::env::set_var(format!("GIT_AUTHOR_{name}"), value);
            std::env::set_var(format!("GIT_COMMITTER_{name}"), value);
        }
        std::env::set_var(
            "PATH",
            format!("{}:{path}", self.root.join("bin").display()),
        );
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().expect("a parent")).expect("create a demo folder");
        fs::write(path, contents).expect("write a demo file");
    }

    fn git(&self, dir: &str, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(self.path(dir))
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn files(&self, dir: &str) {
        self.write(&format!("{dir}/README.md"), README);
        self.write(&format!("{dir}/Cargo.toml"), "[package]\n");
        self.write(&format!("{dir}/src/main.rs"), "fn main() {}\n");
        self.write(&format!("{dir}/src/tides.rs"), "// tides\n");
        self.write(&format!("{dir}/docs/guide.md"), "# Guide\n");
    }

    fn project(&self, name: &str, tags: &str) {
        let dir = format!("Projects/{name}");
        self.files(&dir);
        self.write(
            &format!("{dir}/.navgator.toml"),
            &format!("tags = [{tags}]\n"),
        );
        self.git(&dir, &["init", "-q", "-b", "main"]);
        self.git(&dir, &["add", "-A"]);
        self.git(&dir, &["commit", "-qm", "feat: chart the shallows"]);
        self.git(
            &dir,
            &[
                "remote",
                "add",
                "origin",
                &format!("https://github.com/demo-reef/{name}.git"),
            ],
        );
    }

    /// The bare container layout: `.bare` plus one folder per branch.
    fn container(&self, name: &str, branches: &[&str]) {
        let dir = format!("Projects/{name}");
        let seed = format!("seed/{name}");
        self.files(&seed);
        self.git(&seed, &["init", "-q", "-b", "main"]);
        for message in [
            "feat: grow the first roots",
            "fix: hold the bank",
            "docs: draw the map",
        ] {
            self.git(&seed, &["add", "-A"]);
            self.git(&seed, &["commit", "-q", "--allow-empty", "-m", message]);
        }
        fs::create_dir_all(self.path(&dir)).expect("create the container");
        self.git(
            "",
            &["clone", "-q", "--bare", &seed, &format!("{dir}/.bare")],
        );
        self.git(
            &format!("{dir}/.bare"),
            &[
                "remote",
                "set-url",
                "origin",
                &format!("https://github.com/demo-reef/{name}.git"),
            ],
        );
        let bare = format!("{dir}/.bare");
        self.git(&bare, &["update-ref", "refs/remotes/origin/main", "main"]);
        self.git(
            &bare,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/main",
            ],
        );
        self.git(
            &format!("{dir}/.bare"),
            &["worktree", "add", "-q", "../main", "main"],
        );
        for branch in branches {
            let folder = branch.rsplit('/').next().expect("a name");
            self.git(
                &format!("{dir}/.bare"),
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    branch,
                    &format!("../{folder}"),
                    "main",
                ],
            );
        }
        self.write(
            &format!("{dir}/root-system/src/tides.rs"),
            "// spring tides\n",
        );
        self.write(&format!("{dir}/root-system/src/roots.rs"), "// new\n");
        self.write(
            &format!("{dir}/.navgator.toml"),
            "tags = [\"lang/rust\", \"org/reef\"]\n",
        );
    }

    fn config(&self) -> String {
        let marker = self.path("opened.txt");
        format!(
            r#"# Demo config
[paths]
index_folders = ["{projects}"]

[sort]
default = "alpha-asc" # keep this note

[actions]
include_defaults = false

[[actions.items]]
id = "open-editor"
label = "Open in editor"
icon = "\uf044"
type = "command"
command = "/bin/sh"
args = ["-c", 'printf %s "$1" > {marker}', "open", "{{path}}"]

[[actions.items]]
id = "open-broken"
label = "Open a broken tool"
icon = "\uf0ad"
type = "command"
command = "/bin/sh"
args = ["-c", "echo the tool is not installed >&2; exit 3"]

[[actions.items]]
id = "slow-failure"
label = "Fail slowly"
type = "command"
command = "/bin/sh"
args = ["-c", "sleep 1; echo too late >&2; exit 4"]

[[actions.items]]
id = "open-repo-online"
label = "Open repo online"
icon = "󰖟"
type = "open-url"
url = "{{github_url}}"

[[actions.items]]
id = "navigate-to"
label = "Navigate to"
type = "navigate"

[remote]
refresh_on_toggle = false

[ui]
theme = "{theme}"

[app]
hotkey = "none"
# Only a copy of the script: no test opens a terminal.
terminal = ["/bin/cp", "{{script}}", "{terminal}"]
theme = "{look}"
font_size = 15
"#,
            projects = self.path("Projects").display(),
            marker = marker.display(),
            terminal = self.path("terminal.command").display(),
            look = std::env::var("NAVGATOR_LOOK").unwrap_or_else(|_| "quiet".to_string()),
            theme = std::env::var("NAVGATOR_THEME").unwrap_or_else(|_| "light".to_string()),
        )
    }

    /// Answer the `gh` calls of the preview without a network.
    fn stub_gh(&self) {
        self.write(
            "bin/gh",
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n*readme*|*README*) cat '{}';;\n*) echo '{}';;\nesac\n",
                self.path("seed/mangrove/README.md").display(),
                r#"{"description":"Tide-aware root maps for the demo reef","primaryLanguage":{"name":"Rust"},"defaultBranchRef":{"name":"main"},"stargazerCount":42,"forkCount":3,"issues":{"totalCount":5},"language":"Rust","default_branch":"main","stargazers_count":42,"forks_count":3,"open_issues_count":5}"#
            ),
        );
        fs::set_permissions(self.path("bin/gh"), fs::Permissions::from_mode(0o755))
            .expect("make gh executable");
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

const README: &str = "\
<h1 align=\"center\">Mangrove</h1>

![banner](docs/banner.png)

Maps the roots of a coastline, one tide at a time.

## Install

```sh
brew install demo-reef/tap/mangrove
```

- **Fast** scans of a whole delta
- Works with `kelp-forest` data
";

struct Ui {
    cx: VisualTestAppContext,
    window: AnyWindowHandle,
    navigator: Entity<Navigator>,
    shots: Option<PathBuf>,
    count: usize,
}

impl Ui {
    fn open() -> Self {
        let engine = Engine::start(Vec::new()).expect("the demo config loads");
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        let settings = engine.settings();
        cx.update(|cx| navgator_app::init(&settings, cx));
        let mut navigator = None;
        let window = cx
            .open_offscreen_window(page_size(), |window, cx| {
                let view = cx.new(|cx| Navigator::new(engine, window, cx));
                navigator = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            })
            .expect("the offscreen window opens");
        let navigator = navigator.expect("the window built the navigator");
        cx.update(|cx| Navigator::intercept_keys(&navigator.downgrade(), cx).detach());
        let shots = std::env::var_os("NAVGATOR_SHOTS").map(PathBuf::from);
        if let Some(shots) = &shots {
            fs::create_dir_all(shots).expect("create the screenshot folder");
        }
        let mut ui = Self {
            cx,
            window: window.into(),
            navigator,
            shots,
            count: 0,
        };
        ui.with(|navigator, window, cx| {
            navigator.visible = true;
            navigator.set_focus(Focus::Search, window, cx);
        });
        ui
    }

    fn with<R>(
        &mut self,
        work: impl FnOnce(&mut Navigator, &mut gpui::Window, &mut gpui::Context<Navigator>) -> R,
    ) -> R {
        let navigator = self.navigator.clone();
        self.cx
            .update_window(self.window, |_, window, cx| {
                navigator.update(cx, |navigator, cx| work(navigator, window, cx))
            })
            .expect("the window is open")
    }

    /// Let timers, background work and the provider threads run.
    fn settle(&mut self) {
        // Longer than every timer of the navigator, in simulated time.
        for _ in 0..4 {
            self.cx.advance_clock(Duration::from_millis(100));
            self.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    fn wait_for(&mut self, what: &str, mut done: impl FnMut(&Navigator) -> bool) {
        for _ in 0..200 {
            self.settle();
            if self.with(|navigator, _, _| done(navigator)) {
                return;
            }
        }
        self.shot("timeout");
        panic!("timed out: {what}");
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(self.window, keys);
        self.settle();
    }

    fn text(&mut self, text: &str) {
        self.cx.simulate_input(self.window, text);
        self.settle();
    }

    fn names(&mut self) -> Vec<String> {
        self.with(|navigator, _, _| navigator.results.rows.iter().map(view::row_name).collect())
    }

    fn shot(&mut self, name: &str) {
        let Some(folder) = self.shots.clone() else {
            return;
        };
        self.settle();
        self.count += 1;
        let image = self
            .cx
            .capture_screenshot(self.window)
            .expect("the panel renders");
        image
            .save(folder.join(format!("{:02}-{name}.bmp", self.count)))
            .expect("write the screenshot");
    }
}

fn overlay_name(navigator: &Navigator) -> &'static str {
    match &navigator.overlay {
        None => "none",
        Some(Overlay::Actions { .. }) => "actions",
        Some(Overlay::CreatePicker { .. }) => "create-picker",
        Some(Overlay::CreateForm(_)) => "create-form",
        Some(Overlay::Progress(progress)) if progress.error.is_some() => "error",
        Some(Overlay::Progress(_)) => "progress",
        Some(Overlay::Keys) => "keys",
        Some(Overlay::Themes(_)) => "themes",
        Some(Overlay::Sort(_)) => "sort",
    }
}

/// A name and the check itself.
type Step = (&'static str, fn(&Demo, &mut Ui));

fn main() {
    let demo = Demo::create();
    // First of all: no test may touch the real screen.
    navgator_app::platform::stay_offscreen();
    let mut ui = Ui::open();
    let steps: &[Step] = &[
        ("lists projects and worktrees", lists_projects),
        ("search narrows and highlights", search),
        ("preview shows worktrees, files and git", preview),
        ("enter runs the first action on the worktree", enter_runs),
        ("a failed action says why", failed_action),
        ("the action picker filters", action_picker),
        ("tags edit and save", tags),
        ("a tag filters the list", tag_filter),
        ("create makes a project", create),
        ("delete removes a clean worktree only", delete_worktree),
        ("escape steps back, then hides", escape),
        ("the keys list opens", keys_list),
        ("remote branches join the list", remotes),
        ("the settings form saves and keeps comments", settings_form),
        ("a config that does not load is put back", settings_toml),
        (
            "a config reload cannot change an open picker",
            picker_reload,
        ),
        (
            "a detached failure waits for the open form",
            detached_failure,
        ),
        ("the branch name fills the worktree path", worktree_recipe),
        ("the tag editor keeps its project", tag_owner),
        ("a reload reads tags and dates again", fresh_tags),
        ("quit waits for a create task", quit_waits),
        ("closing the tag editor shows a waiting error", tag_error),
        ("moving on drops a pending Enter", dropped_enter),
        ("known tags follow the typed text", known_tags),
        (
            "settings completions take the keyboard",
            setting_completions,
        ),
        (
            "typing during a save keeps outside edits",
            overlapping_saves,
        ),
        ("clicks leave the keyboard in the search", click_focus),
        ("a failed create gives the form back", failed_create),
        ("new TOML edits need a new warning", toml_warning),
        ("a held arrow key waits before it loads", held_arrow),
        ("navigate opens a terminal in the folder", navigate_to),
        ("the list pages, jumps and clears", list_keys),
        ("the sort menu picks a mode", sort_menu),
        ("backspace keeps the worktree tab", tab_stays),
        ("themes preview, cancel and save", themes),
        ("a wide screen puts the details beside the files", wide),
    ];
    for (name, step) in steps {
        let start = Instant::now();
        step(&demo, &mut ui);
        ui.with(|_, window, _| {
            assert_eq!(
                window.viewport_size(),
                page_size(),
                "{name}: it stays offscreen"
            );
        });
        println!("ok   {name} ({:.1} s)", start.elapsed().as_secs_f32());
    }
    println!("\n{} UI checks passed", steps.len());
    drop(demo);
    // The offscreen platform keeps threads that never end.
    std::process::exit(0);
}

fn lists_projects(_: &Demo, ui: &mut Ui) {
    ui.wait_for("worktree scan", |navigator| {
        navigator.results.rows.len() >= 14
    });
    let names = ui.names();
    assert!(names.contains(&"tidepool".to_string()), "{names:?}");
    assert!(
        names.contains(&"mangrove root-system".to_string()),
        "{names:?}"
    );
    ui.shot("start");
}

fn search(_: &Demo, ui: &mut Ui) {
    ui.text("mangr");
    let names = ui.names();
    assert_eq!(names.first().map(String::as_str), Some("mangrove"));
    assert!(
        names.iter().all(|name| name.contains("mangrove")),
        "{names:?}"
    );
    ui.wait_for("details", |navigator| navigator.detail_tabs().len() == 2);
    ui.shot("search");
}

fn preview(_: &Demo, ui: &mut Ui) {
    ui.keys("right");
    ui.with(|navigator, _, _| {
        assert_eq!(navigator.focus, Focus::Preview);
        assert_eq!(navigator.visible_tabs().len(), 4);
        assert_eq!(navigator.active_tab().expect("a tab").label, "main");
    });
    ui.text("root");
    ui.wait_for("git of the filtered tab", |navigator| {
        navigator.git().is_some_and(|git| {
            git.as_ref()
                .as_ref()
                .is_some_and(|git| !git.untracked.is_empty())
        })
    });
    ui.with(|navigator, _, _| {
        assert_eq!(navigator.visible_tabs().len(), 1);
        navigator
            .detail_scroll
            .set_offset(gpui::point(px(0.), px(0.)));
    });
    ui.keys("right right");
    ui.with(|navigator, _, _| assert_eq!(navigator.focus, Focus::Detail));
    ui.shot("git");
    ui.keys("escape");
    ui.with(|navigator, _, _| assert_eq!(navigator.focus, Focus::Search));
}

fn enter_runs(demo: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| {
        navigator.set_sort(SortMode::Match, cx);
        navigator.set_query("mangrove root".to_string(), window, cx);
    });
    ui.settle();
    ui.keys("enter");
    ui.wait_for("the action hides the panel", |navigator| !navigator.visible);
    let opened = fs::read_to_string(demo.path("opened.txt")).expect("the action ran");
    assert_eq!(
        opened,
        demo.path("Projects/mangrove/root-system").to_string_lossy()
    );
    ui.wait_for("the search resets", |navigator| navigator.query.is_empty());
    ui.with(|navigator, _, _| navigator.visible = true);
}

fn failed_action(_: &Demo, ui: &mut Ui) {
    ui.keys("ctrl-enter down enter");
    ui.wait_for("the error", |navigator| overlay_name(navigator) == "error");
    ui.with(|navigator, _, _| {
        let Some(Overlay::Progress(progress)) = &navigator.overlay else {
            panic!("an error overlay");
        };
        let error = progress.error.as_deref().expect("an error");
        assert!(error.contains("the tool is not installed"), "{error}");
        assert!(navigator.visible, "an error keeps the panel");
    });
    ui.shot("error");
    ui.keys("escape");
    ui.with(|navigator, _, _| assert_eq!(overlay_name(navigator), "none"));
}

fn action_picker(_: &Demo, ui: &mut Ui) {
    ui.keys("ctrl-enter");
    ui.with(|navigator, _, _| assert_eq!(overlay_name(navigator), "actions"));
    ui.shot("actions");
    ui.text("online");
    ui.with(|navigator, _, _| {
        let Some(Overlay::Actions { visible, query, .. }) = &navigator.overlay else {
            panic!("the picker stays open");
        };
        assert_eq!((visible.len(), query.as_str()), (1, "online"));
        assert_eq!(navigator.query, "", "typing must not reach the search");
    });
    ui.keys("escape");
}

fn tags(demo: &Demo, ui: &mut Ui) {
    ui.text("sandbar");
    ui.keys("ctrl-t");
    ui.with(|navigator, _, _| assert_eq!(navigator.focus, Focus::TagEdit));
    ui.shot("tags");
    // A known tag completes; a new one stays as typed.
    ui.text("lang/ru");
    ui.keys("tab");
    ui.text("shore");
    ui.keys("enter");
    ui.with(|navigator, _, _| assert_eq!(navigator.focus, Focus::Preview));
    let saved = fs::read_to_string(demo.path("Projects/sandbar/.navgator.toml")).expect("tags");
    assert!(
        saved.contains("lang/rust") && saved.contains("shore"),
        "{saved}"
    );
    ui.keys("escape escape");
}

fn tag_filter(_: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| navigator.filter_by_tag("shore", window, cx));
    ui.settle();
    assert_eq!(ui.names(), vec!["sandbar"]);
    ui.with(|navigator, window, cx| navigator.filter_by_tag("shore", window, cx));
    ui.settle();
    ui.with(|navigator, _, _| assert_eq!(navigator.query, ""));
}

fn create(demo: &Demo, ui: &mut Ui) {
    ui.keys("ctrl-n");
    ui.with(|navigator, _, _| assert_eq!(overlay_name(navigator), "create-picker"));
    // `j` and `k` move the selection in a picker, so they do not type.
    ui.text("new pro");
    ui.keys("enter");
    ui.with(|navigator, _, _| assert_eq!(overlay_name(navigator), "create-form"));
    // A required value is missing: the form stays and says so.
    ui.keys("enter");
    ui.with(|navigator, _, _| {
        let Some(Overlay::CreateForm(form)) = &navigator.overlay else {
            panic!("the form stays open");
        };
        assert!(form.error.is_some());
    });
    ui.text("anemone");
    ui.keys("down");
    ui.keys("ctrl-u");
    ui.text(&demo.path("Pro").to_string_lossy());
    ui.wait_for("path completions", |navigator| {
        matches!(&navigator.overlay, Some(Overlay::CreateForm(form)) if !form.suggestions.is_empty())
    });
    ui.shot("create");
    ui.keys("tab enter");
    ui.wait_for("the actions of the new project", |navigator| {
        overlay_name(navigator) == "actions"
    });
    assert!(demo.path("Projects/anemone").is_dir());
    ui.keys("escape");
    ui.wait_for("the new project in the list", |navigator| {
        navigator
            .results
            .rows
            .iter()
            .any(|row| view::row_name(row) == "anemone")
    });
}

fn delete_worktree(demo: &Demo, ui: &mut Ui) {
    // `root-system` has uncommitted files, so git refuses to drop it.
    ui.with(|navigator, window, cx| {
        navigator.set_sort(SortMode::Match, cx);
        navigator.set_query("mangrove root".to_string(), window, cx);
    });
    ui.settle();
    ui.keys("ctrl-d");
    ui.wait_for("the refusal", |navigator| {
        overlay_name(navigator) == "error"
    });
    assert!(demo
        .path("Projects/mangrove/root-system/src/roots.rs")
        .exists());
    ui.keys("escape");
    ui.with(|navigator, window, cx| navigator.set_query(String::new(), window, cx));
    ui.settle();
}

fn escape(_: &Demo, ui: &mut Ui) {
    ui.text("kelp");
    ui.keys("right");
    ui.with(|navigator, _, _| assert_eq!(navigator.focus, Focus::Preview));
    ui.keys("escape");
    ui.with(|navigator, _, _| {
        assert_eq!(
            (navigator.focus, navigator.query.as_str()),
            (Focus::Search, "kelp")
        );
    });
    ui.keys("escape");
    ui.with(|navigator, _, _| assert!(navigator.query.is_empty() && navigator.visible));
    ui.keys("escape");
    ui.with(|navigator, _, _| assert!(!navigator.visible));
    ui.with(|navigator, _, _| navigator.visible = true);
}

fn keys_list(_: &Demo, ui: &mut Ui) {
    ui.keys("f1");
    ui.with(|navigator, _, _| assert_eq!(overlay_name(navigator), "keys"));
    ui.shot("keys");
    ui.keys("f1");
    ui.with(|navigator, _, _| assert_eq!(overlay_name(navigator), "none"));
}

fn remotes(demo: &Demo, ui: &mut Ui) {
    let bare = "Projects/mangrove/.bare";
    demo.git(
        bare,
        &["update-ref", "refs/remotes/origin/feat/estuary", "main"],
    );
    ui.with(|navigator, window, cx| navigator.set_query("mangrove".to_string(), window, cx));
    ui.settle();
    ui.keys("ctrl-o");
    ui.wait_for("the remote branch", |navigator| {
        navigator
            .results
            .rows
            .iter()
            .any(|row| view::row_name(row).contains("estuary"))
    });
    ui.shot("remotes");
    ui.keys("ctrl-o");
    assert!(ui.names().iter().all(|name| !name.contains("estuary")));
    ui.with(|navigator, window, cx| navigator.set_query(String::new(), window, cx));
    ui.settle();
}

fn settings_form(demo: &Demo, ui: &mut Ui) {
    ui.keys("cmd-,");
    let settings = ui
        .with(|navigator, _, _| navigator.settings_view.clone())
        .expect("the settings open");
    ui.shot("settings");
    let change = |ui: &mut Ui, path: &str, value: serde_json::Value| {
        let path = path.split('/').map(Seg::key).collect::<Vec<_>>();
        ui.cx.update(|cx| {
            settings.update(cx, |settings, cx| {
                settings.restructure(&path, Some(value), cx)
            });
        });
        ui.settle();
    };
    change(ui, "sort/default", "recents".into());
    change(ui, "app/font_size", 17.into());
    // Unsaved changes survive one Esc.
    ui.keys("escape");
    assert!(ui.with(|navigator, _, _| navigator.settings_view.is_some()));
    ui.keys("cmd-s");
    ui.wait_for("the new font size", |navigator| {
        navigator.settings.app.font_size == Some(17.)
    });
    let text = fs::read_to_string(demo.path("config.toml")).expect("the config");
    assert!(
        text.contains("default = \"recents\" # keep this note"),
        "{text}"
    );
    assert!(text.contains("# Demo config"));
    ui.cx
        .update_window(ui.window, |_, window, cx| {
            settings.update(cx, |settings, cx| settings.set_filter("key", window, cx));
        })
        .expect("the window is open");
    ui.shot("settings-filter");
    change(ui, "app/font_size", 15.into());
    ui.keys("cmd-s");
    ui.wait_for("the old font size", |navigator| {
        navigator.settings.app.font_size == Some(15.)
    });
    ui.keys("escape");
    ui.wait_for("the settings close", |navigator| {
        navigator.settings_view.is_none()
    });
}

fn settings_toml(demo: &Demo, ui: &mut Ui) {
    let before = fs::read_to_string(demo.path("config.toml")).expect("the config");
    ui.keys("cmd-,");
    let settings = ui
        .with(|navigator, _, _| navigator.settings_view.clone())
        .expect("the settings open");
    ui.cx.update(|cx| {
        settings.update(cx, |settings, cx| {
            let path = [Seg::key("app"), Seg::key("hotkey")];
            settings.restructure(&path, Some("alt+nope".into()), cx);
        });
    });
    ui.keys("cmd-s");
    ui.settle();
    let (text, error) = ui
        .cx
        .read(|cx| {
            settings
                .read(cx)
                .status_text()
                .map(|(text, error)| (text.to_string(), error))
        })
        .expect("a status");
    assert!(error && text.contains("alt+nope"), "{text}");
    assert_eq!(
        fs::read_to_string(demo.path("config.toml")).expect("the config"),
        before
    );
    ui.shot("settings-error");
    ui.keys("escape escape");
    ui.wait_for("the settings close", |navigator| {
        navigator.settings_view.is_none()
    });
}

fn picker_reload(demo: &Demo, ui: &mut Ui) {
    let config = fs::read_to_string(demo.path("config.toml")).expect("the config");
    ui.with(|navigator, window, cx| navigator.set_query("tidepool".to_string(), window, cx));
    ui.settle();
    ui.keys("ctrl-enter");
    // Another program empties the action list while the picker is open.
    let start = config.find("[[actions.items]]").expect("actions");
    let end = config.find("[remote]").expect("the next section");
    let only = "[[actions.items]]\nid = \"other\"\nlabel = \"Other\"\ntype = \"command\"\ncommand = \"/usr/bin/false\"\n\n";
    demo.write(
        "config.toml",
        &format!("{}{only}{}", &config[..start], &config[end..]),
    );
    ui.with(|navigator, _, _| navigator.engine.reload())
        .expect("it loads");
    ui.wait_for("the new config", |navigator| {
        navigator.settings.actions.items.len() == 1
    });
    fs::remove_file(demo.path("opened.txt")).expect("remove the old marker");
    ui.keys("enter");
    ui.wait_for("the chosen action", |navigator| !navigator.visible);
    assert!(fs::read_to_string(demo.path("opened.txt"))
        .expect("the action of the open picker ran")
        .ends_with("/tidepool"));
    ui.with(|navigator, _, _| navigator.visible = true);
    demo.write("config.toml", &config);
    ui.with(|navigator, _, _| navigator.engine.reload())
        .expect("it loads");
    ui.wait_for("the old config", |navigator| {
        navigator.settings.actions.items.len() > 1
    });
}

fn detached_failure(_: &Demo, ui: &mut Ui) {
    // Start the slow action, leave it alone and open a form.
    ui.keys("ctrl-enter");
    ui.with(|navigator, window, cx| {
        let action = navigator.settings.actions.items[2].clone();
        assert_eq!(action.label, "Fail slowly");
        navigator.run_action(action, "/tmp".to_string(), window, cx);
        assert_eq!(overlay_name(navigator), "progress");
        navigator.close_overlay(window, cx);
        navigator.open_create(window, cx);
    });
    ui.text("new pro");
    ui.keys("enter");
    ui.text("anem");
    ui.wait_for("the late error as a message", |navigator| {
        navigator
            .toast
            .as_ref()
            .is_some_and(|toast| toast.text.contains("too late"))
    });
    ui.with(|navigator, _, cx| {
        let Some(Overlay::CreateForm(form)) = &navigator.overlay else {
            panic!("the form stays open");
        };
        assert_eq!(form.inputs[0].read(cx).value().as_str(), "anem");
    });
    ui.keys("ctrl-c");
    ui.with(|navigator, _, _| {
        assert_eq!(
            overlay_name(navigator),
            "error",
            "the error comes after the form"
        );
    });
    ui.keys("escape");
}

fn worktree_recipe(demo: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| navigator.set_query("mangrove main".to_string(), window, cx));
    ui.settle();
    ui.keys("ctrl-n");
    ui.text("new bra");
    ui.keys("enter");
    ui.text("spring");
    ui.with(|navigator, _, cx| {
        let Some(Overlay::CreateForm(form)) = &navigator.overlay else {
            panic!("the form is open");
        };
        assert_eq!(form.inputs[2].read(cx).value().as_str(), "../spring");
    });
    ui.keys("enter");
    ui.wait_for("the actions of the new worktree", |navigator| {
        overlay_name(navigator) == "actions"
    });
    assert!(demo.path("Projects/mangrove/spring/README.md").exists());
    ui.with(|navigator, _, _| {
        let Some(Overlay::Actions { path, .. }) = &navigator.overlay else {
            panic!("the picker is open");
        };
        assert!(path.ends_with("/mangrove/spring"), "{path}");
    });
    ui.keys("escape");
}

fn tag_owner(demo: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| navigator.set_query(String::new(), window, cx));
    ui.settle();
    ui.keys("down down down ctrl-t");
    let path = ui.with(|navigator, _, _| {
        navigator
            .tag_edit
            .as_ref()
            .expect("the editor")
            .path
            .clone()
    });
    ui.keys("ctrl-s");
    ui.with(|navigator, _, _| {
        assert_eq!(navigator.row().expect("a row").metadata_path, path);
    });
    // A write that fails keeps the editor and its tags.
    let file = PathBuf::from(&path).join(".navgator.toml");
    let before = fs::read(&file).ok();
    let _ = fs::remove_file(&file);
    fs::create_dir(&file).expect("block the file");
    ui.text("keepme");
    ui.keys("enter");
    ui.with(|navigator, _, _| {
        let edit = navigator.tag_edit.as_ref().expect("the editor stays");
        assert!(edit.tags.contains(&"keepme".to_string()));
    });
    fs::remove_dir(&file).expect("unblock");
    if let Some(before) = before {
        fs::write(&file, before).expect("restore");
    }
    ui.keys("escape");
    // An action would drop the tags, so it has to wait.
    ui.keys("ctrl-t");
    ui.text("draft");
    ui.keys("cmd-k");
    ui.with(|navigator, _, _| {
        assert!(navigator.overlay.is_none() && navigator.tag_edit.is_some());
    });
    ui.keys("escape");
    // Leaving the project closes the editor.
    ui.with(|navigator, window, cx| {
        navigator.edit_tags(window, cx);
        navigator.select(0, cx);
        assert!(navigator.tag_edit.is_none());
    });
    ui.keys("escape");
    let _ = demo;
}

fn fresh_tags(demo: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| navigator.set_query("tidepool".to_string(), window, cx));
    ui.settle();
    let path = ui.with(|navigator, _, _| navigator.row().expect("a row").metadata_path.clone());
    let file = PathBuf::from(&path).join(".navgator.toml");
    let before = fs::read(&file).ok();
    fs::write(&file, "tags = [\"from-elsewhere\"]\n").expect("write tags");
    ui.with(|navigator, _, _| navigator.engine.reload())
        .expect("it loads");
    ui.wait_for("the new tag", |navigator| {
        navigator
            .row()
            .is_some_and(|row| row.tags.iter().any(|tag| tag.name == "from-elsewhere"))
    });
    match before {
        Some(before) => fs::write(&file, before).expect("restore"),
        None => fs::remove_file(&file).expect("restore"),
    }
    ui.with(|navigator, _, _| navigator.engine.reload())
        .expect("it loads");
    ui.settle();
    let _ = demo;
}

fn quit_waits(demo: &Demo, ui: &mut Ui) {
    let marker = demo.path("slow-create");
    ui.with(|navigator, window, cx| {
        let mut item = navigator.settings.create.items[0].clone();
        item.prompts.clear();
        item.current_dir = None;
        item.shell = format!("sleep 1; echo step; mkdir '{}'", marker.display());
        item.success_path = marker.to_string_lossy().into_owned();
        navigator.open_create_form(0, item, None, window, cx);
        // The app would quit here; the task has to finish first.
        navigator.request(Request::Quit, window, cx);
        assert!(std::mem::take(&mut navigator.quitting), "it waits");
        // A click in the first moment of the task must not replace it.
        navigator.open_settings(window, cx);
        assert!(navigator.settings_view.is_none());
    });
    ui.wait_for("the end of the task", |navigator| {
        overlay_name(navigator) == "actions"
    });
    assert!(marker.exists());
    ui.keys("escape");
}

fn tag_error(_: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| {
        let action = navigator.settings.actions.items[2].clone();
        assert_eq!(action.label, "Fail slowly");
        navigator.run_action(action, "/tmp".to_string(), window, cx);
        navigator.close_overlay(window, cx);
        navigator.edit_tags(window, cx);
    });
    ui.wait_for("the late error as a message", |navigator| {
        navigator
            .toast
            .as_ref()
            .is_some_and(|toast| toast.text.contains("too late"))
    });
    ui.with(|navigator, _, _| assert!(navigator.overlay.is_none()));
    ui.keys("escape");
    ui.with(|navigator, _, _| {
        assert_eq!(overlay_name(navigator), "error");
        assert!(navigator.tag_edit.is_none());
    });
    ui.keys("escape");
    ui.with(|navigator, window, cx| navigator.set_focus(Focus::Search, window, cx));
}

fn dropped_enter(_: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| {
        navigator.set_query(String::new(), window, cx);
        // A new epoch: the worktree of the project is not known.
        navigator.show(window, cx);
        navigator.start_target(TargetAction::Picker, Some(1), window, cx);
        navigator.select(3, cx);
    });
    ui.settle();
    ui.with(|navigator, _, _| assert!(navigator.overlay.is_none()));
    // A hide drops it as well.
    ui.with(|navigator, window, cx| {
        navigator.show(window, cx);
        navigator.start_target(TargetAction::Picker, Some(2), window, cx);
        navigator.dismiss(false, window, cx);
        navigator.show(window, cx);
    });
    ui.settle();
    ui.with(|navigator, _, _| assert!(navigator.overlay.is_none()));
    // Without the move, the picker opens.
    ui.with(|navigator, window, cx| {
        navigator.show(window, cx);
        navigator.start_target(TargetAction::Picker, Some(3), window, cx);
    });
    ui.wait_for("the picker", |navigator| {
        overlay_name(navigator) == "actions"
    });
    ui.keys("escape");
}

fn known_tags(_: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| navigator.set_query(String::new(), window, cx));
    ui.settle();
    ui.keys("ctrl-t");
    let all = ui.with(|navigator, _, cx| navigator.tag_suggestions(cx).len());
    ui.text("typescr");
    ui.shot("tag-filter");
    let some = ui.with(|navigator, _, cx| navigator.tag_suggestions(cx));
    assert!(
        some.len() < all && some.iter().all(|tag| tag.contains("typescr")),
        "{some:?}"
    );
    // A click elsewhere ends the edit.
    ui.with(|navigator, window, cx| {
        navigator.set_focus(Focus::Search, window, cx);
        assert!(navigator.tag_edit.is_none());
    });
}

fn setting_completions(_: &Demo, ui: &mut Ui) {
    ui.keys("cmd-,");
    let settings = ui.with(|navigator, window, cx| {
        let settings = navigator
            .settings_view
            .clone()
            .expect("the settings are open");
        settings.update(cx, |settings, cx| settings.set_filter("paths", window, cx));
        settings
    });
    ui.settle();
    // Tab until a field with completions has the keyboard. An offscreen window
    // is not active and gets no focus events, so type to ask for them.
    let mut open = false;
    for _ in 0..40 {
        ui.keys("tab");
        ui.text("/");
        open = ui.with(|_, _, cx| settings.read(cx).choices() > 0);
        if open {
            break;
        }
    }
    assert!(open, "a field with completions");
    ui.keys("down");
    ui.shot("setting-completions");
    ui.keys("enter");
    ui.with(|_, _, cx| assert_eq!(settings.read(cx).choices(), 0, "Enter takes one"));
    ui.with(|navigator, window, cx| navigator.close_settings(window, cx));
}

fn overlapping_saves(demo: &Demo, ui: &mut Ui) {
    let config = fs::read_to_string(demo.path("config.toml")).expect("the config");
    assert!(config.contains("[app]"), "{config}");
    ui.keys("cmd-,");
    ui.with(|navigator, window, cx| {
        let settings = navigator.settings_view.clone().expect("the settings open");
        settings.update(cx, |settings, cx| {
            let set = |settings: &mut navgator_app::settings_view::SettingsView,
                       path: &str,
                       value: serde_json::Value,
                       cx: &mut gpui::Context<_>| {
                let path = path.split('/').map(Seg::key).collect::<Vec<_>>();
                settings.restructure(&path, Some(value), cx);
            };
            set(settings, "app/font_size", 18.into(), cx);
            // Another program adds a setting before the save.
            let outside = config.replacen("[app]", "[app]\nhide_on_blur = false", 1);
            demo.write("config.toml", &outside);
            settings.save(window, cx);
            // The user goes on before the save ends.
            set(settings, "sort/default", "alpha-desc".into(), cx);
        });
    });
    ui.wait_for("the first save", |navigator| {
        navigator.settings.app.font_size == Some(18.)
    });
    ui.keys("cmd-s");
    ui.wait_for("the second save", |navigator| {
        navigator.settings.default_sort == SortMode::AlphaDesc
    });
    let text = fs::read_to_string(demo.path("config.toml")).expect("the config");
    assert!(text.contains("hide_on_blur = false"), "{text}");
    ui.keys("escape");
    demo.write("config.toml", &config);
    ui.with(|navigator, _, _| navigator.engine.reload())
        .expect("it loads");
    ui.settle();
}

fn click_focus(_: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| {
        navigator.set_focus(Focus::Search, window, cx);
        navigator.set_query(String::new(), window, cx);
    });
    ui.settle();
    // The sort button at the top right, and the empty part of the footer with
    // both mouse buttons.
    let size = page_size();
    let rem = ui.with(|_, window, _| window.rem_size());
    let button = gpui::point(size.width - rem * 10., rem * 1.7);
    ui.cx
        .simulate_click(ui.window, button, gpui::Modifiers::default());
    ui.settle();
    ui.with(|navigator, _, _| assert_eq!(overlay_name(navigator), "sort"));
    ui.keys("escape");
    let empty = gpui::point(size.width * 0.8, size.height - px(8.));
    for mouse in [gpui::MouseButton::Left, gpui::MouseButton::Right] {
        let none = gpui::Modifiers::default();
        ui.cx.simulate_mouse_down(ui.window, empty, mouse, none);
        ui.cx.simulate_mouse_up(ui.window, empty, mouse, none);
        ui.settle();
    }
    ui.text("kelp");
    ui.with(|navigator, window, cx| {
        assert_eq!(navigator.query, "kelp");
        navigator.set_query(String::new(), window, cx);
    });
}

fn failed_create(_: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| {
        let mut item = navigator.settings.create.items[0].clone();
        item.prompts.truncate(1);
        item.shell = "echo no >&2; exit 1".to_string();
        item.success_path = "/".to_string();
        navigator.open_create_form(0, item, None, window, cx);
    });
    ui.text("anemone-2");
    ui.keys("enter");
    ui.wait_for("the error", |navigator| overlay_name(navigator) == "error");
    ui.keys("escape");
    ui.with(|navigator, _, cx| {
        let Some(Overlay::CreateForm(form)) = &navigator.overlay else {
            panic!("the form returns");
        };
        assert_eq!(form.inputs[0].read(cx).value().as_str(), "anemone-2");
    });
    ui.keys("ctrl-c");
}

fn toml_warning(_: &Demo, ui: &mut Ui) {
    ui.keys("cmd-,");
    let settings = ui.with(|navigator, window, cx| {
        let settings = navigator.settings_view.clone().expect("the settings open");
        settings.update(cx, |settings, cx| settings.show_toml(window, cx));
        settings
    });
    ui.settle();
    ui.text("# one");
    ui.keys("escape");
    ui.text("# two");
    ui.keys("escape");
    assert!(
        ui.with(|navigator, _, _| navigator.settings_view.is_some()),
        "it warns again"
    );
    ui.with(|_, _, cx| assert!(settings.read(cx).is_dirty(cx)));
    ui.keys("escape");
    ui.wait_for("the settings close", |navigator| {
        navigator.settings_view.is_none()
    });
}

fn held_arrow(_: &Demo, ui: &mut Ui) {
    ui.with(|navigator, _, cx| {
        navigator.select(0, cx);
        // The first move may load at once, the ones right after it may not.
        navigator.select(1, cx);
        for row in 2..7 {
            navigator.select(row, cx);
            assert!(!navigator.has_looked(), "row {row} waits");
        }
    });
    ui.settle();
    assert!(ui.with(|navigator, _, _| navigator.has_looked()));
}

fn navigate_to(demo: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| navigator.set_query("tidepool".to_string(), window, cx));
    ui.settle();
    ui.keys("ctrl-enter");
    ui.text("navigate");
    ui.keys("enter");
    ui.wait_for("the action hides the panel", |navigator| !navigator.visible);
    let script = fs::read_to_string(demo.path("terminal.command")).expect("the terminal ran");
    assert!(script.contains("/tidepool' ||"), "{script}");
    assert!(script.contains("exec \"${SHELL"), "{script}");
    ui.with(|navigator, _, _| navigator.visible = true);
}

fn list_keys(_: &Demo, ui: &mut Ui) {
    let at = |ui: &mut Ui| ui.with(|navigator, _, _| navigator.selected);
    let last = ui.with(|navigator, _, _| navigator.results.rows.len() - 1);
    ui.keys("cmd-down");
    assert_eq!(at(ui), last);
    ui.keys("cmd-up");
    assert_eq!(at(ui), 0);
    ui.keys("pagedown");
    assert!(at(ui) > 5, "{}", at(ui));
    ui.keys("pageup");
    assert_eq!(at(ui), 0);
    // The cursor keys of the search still work.
    ui.text("eef");
    ui.keys("cmd-left");
    ui.text("r");
    ui.keys("cmd-right");
    ui.text("s");
    assert_eq!(ui.with(|navigator, _, _| navigator.query.clone()), "reefs");
    ui.shot("clear");
    ui.keys("ctrl-u");
    assert!(ui.with(|navigator, _, _| navigator.query.is_empty()));
}

fn sort_menu(_: &Demo, ui: &mut Ui) {
    let before = ui.with(|navigator, _, _| navigator.sort);
    ui.with(|navigator, window, cx| navigator.show_sort(window, cx));
    ui.shot("sort");
    ui.keys("down enter");
    let after = ui.with(|navigator, _, _| navigator.sort);
    assert_eq!(after, before.next());
    ui.with(|navigator, window, cx| {
        assert_eq!(overlay_name(navigator), "none");
        navigator.choose_sort(before, window, cx);
    });
    ui.keys("cmd-r");
    ui.with(|navigator, _, _| assert!(navigator.toast.is_some()));
}

fn tab_stays(_: &Demo, ui: &mut Ui) {
    ui.with(|navigator, window, cx| navigator.set_query("mangrove".to_string(), window, cx));
    ui.wait_for("the worktrees", |navigator| {
        navigator.visible_tabs().len() > 2
    });
    ui.keys("right right right");
    let tab = ui.with(|navigator, _, _| (navigator.focus == Focus::Preview, navigator.tab));
    assert!(tab.0 && tab.1 > 0, "{tab:?}");
    ui.keys("backspace ctrl-u");
    assert_eq!(ui.with(|navigator, _, _| navigator.tab), tab.1);
    ui.keys("escape");
    ui.with(|navigator, window, cx| navigator.set_query(String::new(), window, cx));
}

fn themes(demo: &Demo, ui: &mut Ui) {
    let shown = |ui: &mut Ui| ui.with(|_, _, cx| Palette::get(cx).theme);
    let first = shown(ui);
    ui.keys("cmd-t");
    ui.shot("themes");
    ui.keys("right");
    let other = shown(ui);
    assert_ne!(other, first, "the page shows the theme before it is chosen");
    ui.keys("escape");
    assert_eq!(shown(ui), first, "Esc keeps the old one");

    ui.keys("cmd-t right enter");
    ui.wait_for("the saved theme", |navigator| {
        navigator.settings.app.theme == other
    });
    assert_eq!(shown(ui), other);
    let config = || fs::read_to_string(demo.path("config.toml")).expect("the config");
    assert!(config().contains(&format!("theme = \"{}\"", other.as_str())));
    assert!(config().contains("# keep this note"), "{}", config());
    // Around to the first one again.
    ui.with(|navigator, window, cx| {
        let index = AppTheme::ALL.iter().position(|theme| *theme == first);
        navigator.use_theme(index.expect("a theme"), window, cx);
    });
    ui.wait_for("the first theme", |navigator| {
        navigator.settings.app.theme == first
    });
    assert_eq!(shown(ui), first);
}

fn wide(_: &Demo, ui: &mut Ui) {
    // 1720 points at 15 points per rem is a large external screen.
    let is_wide = page_size().width >= px(1600.);
    ui.with(|navigator, window, cx| navigator.set_query("mangrove".to_string(), window, cx));
    ui.wait_for("details", |navigator| navigator.detail_tabs().len() == 2);
    ui.with(|navigator, window, _| {
        assert_eq!(
            navigator.wide,
            is_wide,
            "{:?} at {:?} per rem",
            window.viewport_size(),
            window.rem_size()
        );
    });
    ui.shot("page");
}

/// A laptop screen, or a large one with `NAVGATOR_WIDE=1`.
fn page_size() -> gpui::Size<gpui::Pixels> {
    if std::env::var_os("NAVGATOR_WIDE").is_some() {
        size(px(1720.), px(720.))
    } else {
        size(px(1280.), px(800.))
    }
}
