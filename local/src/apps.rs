//! "Open in ..." with the apps that this Mac has.

use crate::address;
use navgator_core::{
    item::{kind, Icon, Item},
    plugin::{Action, Effect, Info, Look, Outcome, Plugin, Sink, Step, Values},
    problem::Problem,
    world::{Place, World},
};
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};
use objc2_uniform_type_identifiers::UTType;
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Look for new apps after this time.
const FRESH: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Editor,
    Terminal,
    Finder,
    /// Shows the history of a repo.
    Git,
    Browser,
    /// The user named it in the settings.
    Other,
}

/// How an app takes a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Take {
    /// As a document, the way Finder hands it over.
    Document,
    /// After these arguments, to a new copy of the app.
    Arguments(&'static [&'static str]),
}

struct Kind {
    id: &'static str,
    /// What people call it.
    name: &'static str,
    role: Role,
    take: Take,
}

const fn app(id: &'static str, name: &'static str, role: Role) -> Kind {
    Kind {
        id,
        name,
        role,
        take: Take::Document,
    }
}

/// The usual order. The editor that opens source files in Finder goes first.
const APPS: &[Kind] = &[
    app("dev.zed.Zed", "Zed", Role::Editor),
    app("com.todesktop.230313mzl4w4u92", "Cursor", Role::Editor),
    app("com.microsoft.VSCode", "VS Code", Role::Editor),
    app(
        "com.microsoft.VSCodeInsiders",
        "VS Code Insiders",
        Role::Editor,
    ),
    app("com.vscodium", "VSCodium", Role::Editor),
    app("com.exafunction.windsurf", "Windsurf", Role::Editor),
    app("dev.zed.Zed-Preview", "Zed Preview", Role::Editor),
    app("com.sublimetext.4", "Sublime Text", Role::Editor),
    app("com.jetbrains.intellij", "IntelliJ IDEA", Role::Editor),
    app(
        "com.jetbrains.intellij.ce",
        "IntelliJ IDEA CE",
        Role::Editor,
    ),
    app("com.jetbrains.WebStorm", "WebStorm", Role::Editor),
    app("com.jetbrains.pycharm", "PyCharm", Role::Editor),
    app("com.jetbrains.pycharm.ce", "PyCharm CE", Role::Editor),
    app("com.jetbrains.rustrover", "RustRover", Role::Editor),
    app("com.jetbrains.goland", "GoLand", Role::Editor),
    app("com.jetbrains.rider", "Rider", Role::Editor),
    app("com.jetbrains.CLion", "CLion", Role::Editor),
    app("com.jetbrains.PhpStorm", "PhpStorm", Role::Editor),
    app("com.jetbrains.rubymine", "RubyMine", Role::Editor),
    app("com.google.android.studio", "Android Studio", Role::Editor),
    app("com.panic.Nova", "Nova", Role::Editor),
    app("com.macromates.TextMate", "TextMate", Role::Editor),
    app("com.barebones.bbedit", "BBEdit", Role::Editor),
    app("org.vim.MacVim", "MacVim", Role::Editor),
    app("com.neovide.neovide", "Neovide", Role::Editor),
    app("com.apple.dt.Xcode", "Xcode", Role::Editor),
    app("com.mitchellh.ghostty", "Ghostty", Role::Terminal),
    app("com.googlecode.iterm2", "iTerm", Role::Terminal),
    app("dev.warp.Warp-Stable", "Warp", Role::Terminal),
    Kind {
        id: "net.kovidgoyal.kitty",
        name: "kitty",
        role: Role::Terminal,
        take: Take::Arguments(&["--directory"]),
    },
    Kind {
        id: "com.github.wez.wezterm",
        name: "WezTerm",
        role: Role::Terminal,
        take: Take::Arguments(&["start", "--cwd"]),
    },
    Kind {
        id: "org.alacritty",
        name: "Alacritty",
        role: Role::Terminal,
        take: Take::Arguments(&["--working-directory"]),
    },
    app("com.apple.Terminal", "Terminal", Role::Terminal),
    app("com.apple.finder", "Finder", Role::Finder),
    app("com.cocoatech.PathFinder", "Path Finder", Role::Finder),
    app("com.DanPristupov.Fork", "Fork", Role::Git),
    app("com.fournova.Tower3", "Tower", Role::Git),
    app("com.github.GitHubClient", "GitHub Desktop", Role::Git),
    app("com.sublimemerge", "Sublime Merge", Role::Git),
    app("com.axosoft.gitkraken", "GitKraken", Role::Git),
    app("com.torusknot.SourceTreeNotMAS", "Sourcetree", Role::Git),
    app("com.apple.Safari", "Safari", Role::Browser),
    app("com.google.Chrome", "Chrome", Role::Browser),
    app("company.thebrowser.Browser", "Arc", Role::Browser),
    app("app.zen-browser.zen", "Zen", Role::Browser),
    app("org.mozilla.firefox", "Firefox", Role::Browser),
    app("com.brave.Browser", "Brave", Role::Browser),
    app("com.microsoft.edgemac", "Edge", Role::Browser),
    app("com.vivaldi.Vivaldi", "Vivaldi", Role::Browser),
];

/// The path as the user writes it: `~` is the home folder.
pub(crate) fn full_path(path: &str) -> PathBuf {
    match (path.strip_prefix('~'), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            PathBuf::from(home).join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(path),
    }
}

/// An app from its bundle id, name or path.
pub fn find(app: &str) -> Option<PathBuf> {
    if app.contains('/') {
        return Some(full_path(app)).filter(|path| path.is_dir());
    }
    let by_id = NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(app));
    if let Some(path) = by_id.and_then(|url| url.path()) {
        return Some(path.to_string().into());
    }
    let name = format!("{}.app", app.trim_end_matches(".app"));
    [
        "/Applications",
        "~/Applications",
        "/System/Applications",
        "/System/Applications/Utilities",
        "/System/Library/CoreServices",
    ]
    .iter()
    .map(|folder| full_path(folder).join(&name))
    .find(|path| path.is_dir())
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Found {
    /// Its bundle id, or the word in the settings.
    id: String,
    name: String,
    path: PathBuf,
    role: Role,
    take: Take,
    /// What macOS opens source files or addresses with.
    usual: bool,
    /// The settings put it before the others.
    first: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    first: Vec<String>,
    hide: Vec<String>,
}

/// Which apps this Mac has, and those that the settings name.
fn look(settings: &Settings) -> Vec<Found> {
    autoreleasepool(|_| {
        let workspace = NSWorkspace::sharedWorkspace();
        let path =
            |url: Option<objc2::rc::Retained<NSURL>>| Some(PathBuf::from(url?.path()?.to_string()));
        let web = NSURL::URLWithString(&NSString::from_str("https://example.com"));
        let browser = path(web.and_then(|web| workspace.URLForApplicationToOpenURL(&web)));
        let source = UTType::typeWithIdentifier(&NSString::from_str("public.source-code"));
        let editor =
            path(source.and_then(|kind| workspace.URLForApplicationToOpenContentType(&kind)));
        let mut found = APPS
            .iter()
            .filter_map(|app| {
                let path = find(app.id)?;
                // Xcode opens source files until the user says otherwise, so
                // that says nothing about the user.
                let usual = match app.role {
                    Role::Editor => Some(&path) == editor.as_ref() && app.name != "Xcode",
                    Role::Browser => Some(&path) == browser.as_ref(),
                    _ => false,
                };
                Some(Found {
                    id: app.id.to_string(),
                    name: app.name.to_string(),
                    path,
                    role: app.role,
                    take: app.take,
                    usual,
                    first: false,
                })
            })
            .collect::<Vec<_>>();
        for wanted in &settings.first {
            if !found.iter().any(|app| app.is(wanted)) {
                found.extend(find(wanted).map(|path| {
                    Found {
                        id: wanted.clone(),
                        name: path
                            .file_stem()
                            .map_or_else(|| wanted.clone(), |name| name.to_string_lossy().into()),
                        path,
                        role: Role::Other,
                        take: Take::Document,
                        usual: false,
                        first: false,
                    }
                }));
            }
        }
        found
    })
}

fn order(mut found: Vec<Found>, settings: &Settings) -> Vec<Found> {
    found.retain(|app| !settings.hide.iter().any(|name| app.is(name)));
    for app in &mut found {
        app.first = settings.first.iter().any(|name| app.is(name));
    }
    // The sort is stable, so the order of the table stays inside each part.
    found.sort_by_key(|app| {
        let first = settings.first.iter().position(|name| app.is(name));
        (first.unwrap_or(usize::MAX), !app.usual)
    });
    found
}

impl Found {
    fn save(&self) -> Saved {
        let path = self.path.clone();
        (self.id.clone(), self.name.clone(), path, self.usual)
    }

    fn load((id, name, path, usual): Saved) -> Self {
        let known = APPS.iter().find(|app| app.id == id);
        Self {
            role: known.map_or(Role::Other, |app| app.role),
            take: known.map_or(Take::Document, |app| app.take),
            id,
            name,
            path,
            usual,
            first: false,
        }
    }

    fn is(&self, name: &str) -> bool {
        let stem = self.path.file_stem().and_then(|stem| stem.to_str());
        [Some(self.id.as_str()), Some(&self.name), stem]
            .into_iter()
            .flatten()
            .any(|have| have.eq_ignore_ascii_case(name.trim_end_matches(".app")))
    }

    fn open(&self, what: &str) -> Effect {
        let path = self.path.to_string_lossy().into_owned();
        let args = match self.take {
            Take::Document => vec!["-a".to_string(), path, what.to_string()],
            Take::Arguments(before) => ["-n", "-a", &path, "--args"]
                .into_iter()
                .chain(before.iter().copied())
                .chain([what])
                .map(str::to_string)
                .collect(),
        };
        launch(args)
    }
}

fn launch(args: Vec<String>) -> Effect {
    Effect::Launch {
        program: "/usr/bin/open".to_string(),
        args,
        folder: None,
    }
}

/// The last list, for the start of the app. The path of an app says nothing
/// about the user, but the cache is for them alone anyway.
const LIST: &str = "apps.json";

/// One app in it: id, name, path, and whether macOS opens things with it.
type Saved = (String, String, PathBuf, bool);

struct State {
    settings: Settings,
    /// In the order of the table, with the hidden ones.
    apps: Vec<Found>,
    looked: Option<Instant>,
    looking: bool,
}

/// macOS can take its time for the first question, or wait until the user
/// allows something. So only [`Plugin::look`] and `run` ask, on a worker, and
/// the actions come from the last list.
pub struct Apps {
    world: Arc<dyn World>,
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().expect("no thread panics with the lock")
}

/// Ask macOS, and keep the answer. Whether it is another one.
fn look_again(world: &dyn World, state: &Mutex<State>) -> bool {
    look_with(world, state, look)
}

fn look_with(
    world: &dyn World,
    state: &Mutex<State>,
    look: impl Fn(&Settings) -> Vec<Found>,
) -> bool {
    let mut settings = lock(state).settings.clone();
    let (saved, news) = loop {
        let found = look(&settings);
        let mut state = lock(state);
        // Other settings can name another app, and nobody else looks now.
        if state.settings != settings {
            settings = state.settings.clone();
            continue;
        }
        let saved = found.iter().map(Found::save).collect::<Vec<_>>();
        let news = state.apps != found;
        state.apps = found;
        state.looked = Some(Instant::now());
        state.looking = false;
        break (saved, news);
    };
    // Without the file, the next start only knows less for a moment.
    if let Ok(text) = serde_json::to_string(&saved) {
        let _ = world.write(Place::Cache, LIST, &text);
    }
    news
}

impl Apps {
    pub fn new(world: Arc<dyn World>) -> Self {
        let text = world.read(Place::Cache, LIST).ok().flatten();
        let saved = text.and_then(|text| serde_json::from_str::<Vec<Saved>>(&text).ok());
        let apps = saved.into_iter().flatten().map(Found::load).collect();
        let state = State {
            settings: Settings::default(),
            apps,
            looked: None,
            looking: false,
        };
        Self {
            world,
            state: Arc::new(Mutex::new(state)),
        }
    }

    fn apps(&self) -> Vec<Found> {
        let state = lock(&self.state);
        order(state.apps.clone(), &state.settings)
    }
}

/// The address that an action opens: the page of the item or its website.
fn address_of<'a>(item: &'a Item, what: &str) -> Option<&'a str> {
    let url = match what {
        "page" => item.url.as_deref(),
        "site" => item.site.as_ref().map(|site| site.url.as_str()),
        _ => None,
    };
    url.filter(|url| address::web(url).is_some())
}

fn actions(item: &Item, apps: &[Found]) -> Vec<Action> {
    let mut actions = Vec::new();
    let mut add = |id: String, label: String, app: &Found, rank: i32| {
        actions.push(Action {
            id,
            label,
            icon: Some(Icon::App(app.path.to_string_lossy().into_owned())),
            rank,
            ..Action::default()
        });
    };
    let count = apps.len() as i32;
    for (at, app) in apps.iter().enumerate() {
        // Steps of 100 between the roles leave room for other plugins.
        let place = count - at as i32;
        if app.role == Role::Browser {
            for (what, name, rank) in [("site", "website", 400), ("page", "page", 300)] {
                // One browser is enough, unless the user named more.
                if address_of(item, what).is_some() && (app.usual || app.first) {
                    let rank = if app.usual { rank + place } else { 100 + place };
                    let label = format!("Open {name} in {}", app.name);
                    add(format!("{what}:{}", app.id), label, app, rank);
                }
            }
            continue;
        }
        if item.path.is_none() {
            continue;
        }
        let file = item.kind == kind::FILE;
        let rank = match (app.role, item.kind.as_str()) {
            // A folder of repos is something to look around in.
            _ if app.first => 900,
            (Role::Finder, kind::GROUP) => 850,
            (Role::Other, _) => 800,
            (Role::Editor, _) => 800,
            (Role::Terminal, _) if !file => 700,
            (Role::Finder, _) => 600,
            (Role::Git, kind::REPO | kind::WORKTREE) => 500,
            _ => continue,
        };
        let label = if app.role == Role::Finder && file {
            format!("Show in {}", app.name)
        } else {
            format!("Open in {}", app.name)
        };
        add(format!("path:{}", app.id), label, app, rank + place);
    }
    actions
}

fn effect(item: &Item, action: &str, apps: &[Found]) -> Result<Effect, Problem> {
    let missing = || Problem::new("This action does not fit the item");
    let (what, id) = action.split_once(':').ok_or_else(missing)?;
    let app = apps.iter().find(|app| app.id == id).ok_or_else(missing)?;
    if !app.path.exists() {
        return Err(Problem::new(format!("Cannot open {}", app.name))
            .because(format!("{} is not there any more", app.path.display())));
    }
    if what != "path" {
        return address_of(item, what)
            .map(|url| app.open(url))
            .ok_or_else(missing);
    }
    let path = item.path.as_deref().ok_or_else(missing)?;
    if !Path::new(path).exists() {
        return Err(Problem::new(format!("Cannot open {}", item.name))
            .because(format!("{path} is not there any more")));
    }
    Ok(if app.id == "com.apple.finder" && item.kind == kind::FILE {
        launch(vec!["-R".to_string(), path.to_string()])
    } else {
        app.open(path)
    })
}

impl Plugin for Apps {
    fn info(&self) -> Info {
        let names = |about: &str| {
            json!({
                "type": "array",
                "items": { "type": "string" },
                "description": about,
            })
        };
        Info {
            id: "apps".to_string(),
            name: "Apps".to_string(),
            about: "Opens items in the editors, terminals and browsers of this Mac".to_string(),
            icon: Some(Icon::App("com.apple.finder".to_string())),
            source: None,
            settings: Some(json!({
                "type": "object",
                "properties": {
                    "first": names("Apps that come first, by name, such as \"Zed\". Any app that opens a folder works."),
                    "hide": names("Apps to leave out, by name."),
                },
            })),
            ..Info::default()
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = if settings.is_null() {
            Settings::default()
        } else {
            serde_json::from_value(settings.clone()).map_err(|error| {
                Problem::new("The settings of the apps have a mistake").because(error)
            })?
        };
        let mut state = lock(&self.state);
        if state.settings != settings {
            state.settings = settings;
            // They can name an app that is not in the list.
            state.looked = None;
        }
        Ok(())
    }

    fn actions(&self, item: &Item) -> Vec<Action> {
        actions(item, &self.apps())
    }

    fn look(&self, _: &Item) -> Option<Look> {
        let mut state = lock(&self.state);
        let fresh = state.looked.is_some_and(|at| at.elapsed() < FRESH);
        if fresh || state.looking {
            return None;
        }
        state.looking = true;
        let (world, state) = (Arc::clone(&self.world), Arc::clone(&self.state));
        Some(Box::new(move || look_again(&*world, &state)))
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        if lock(&self.state).apps.is_empty() {
            look_again(&*self.world, &self.state);
        }
        let result = item
            .ok_or_else(|| Problem::new("There is nothing to open"))
            .and_then(|item| effect(item, action, &self.apps()));
        sink.done(result.map(|effect| {
            sink.put(Step::Finished(Outcome {
                then: Some(effect),
                ..Outcome::default()
            }));
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::item::{ItemId, Site};

    fn mac(names: &[&str], usual: &[&str]) -> Vec<Found> {
        APPS.iter()
            .filter(|app| names.contains(&app.name))
            .map(|app| Found {
                id: app.id.to_string(),
                name: app.name.to_string(),
                // It exists, which is all that opening asks for.
                path: "/".into(),
                role: app.role,
                take: app.take,
                usual: usual.contains(&app.name),
                first: false,
            })
            .collect()
    }

    fn labels(item: &Item, apps: &[Found]) -> Vec<String> {
        let mut actions = actions(item, apps);
        actions.sort_by_key(|action| -action.rank);
        actions.into_iter().map(|action| action.label).collect()
    }

    fn repo() -> Item {
        let mut item = Item::new(ItemId::path("/"), kind::REPO, "acorn");
        item.path = Some("/".to_string());
        item
    }

    #[test]
    fn settings_that_change_during_a_look_get_another_one() {
        use std::cell::Cell;
        let folder = tempfile::tempdir().expect("a folder");
        let place = |name| folder.path().join(name);
        let world =
            crate::world::Mac::at(place("."), place("config"), place("user"), place("cache"));
        let state = Mutex::new(State {
            settings: Settings::default(),
            apps: Vec::new(),
            looked: None,
            looking: true,
        });
        let looks = Cell::new(0);
        let news = look_with(&world, &state, |settings| {
            looks.set(looks.get() + 1);
            if looks.get() == 1 {
                lock(&state).settings.first = vec!["zed".to_string()];
            }
            let zed = settings.first.contains(&"zed".to_string());
            mac(if zed { &["Zed"] } else { &["Kitty"] }, &[])
        });
        let state = lock(&state);
        assert!(news && state.looked.is_some() && !state.looking);
        assert_eq!((looks.get(), state.apps[0].name.as_str()), (2, "Zed"));
    }

    #[test]
    fn the_editor_comes_first_and_the_user_decides() {
        let all = [
            "Zed", "VS Code", "Kitty", "Terminal", "Finder", "Safari", "Fork",
        ];
        let apps = order(mac(&all, &["VS Code"]), &Settings::default());
        assert_eq!(
            labels(&repo(), &apps),
            [
                "Open in VS Code",
                "Open in Zed",
                "Open in Terminal",
                "Open in Finder",
                "Open in Fork"
            ]
        );
        let settings = Settings {
            first: vec!["zed".to_string(), "finder".to_string()],
            hide: vec!["Fork".to_string(), "terminal".to_string()],
        };
        let apps = order(mac(&all, &["VS Code"]), &settings);
        assert_eq!(
            labels(&repo(), &apps),
            ["Open in Zed", "Open in Finder", "Open in VS Code"]
        );
    }

    #[test]
    fn each_kind_of_item_has_what_fits() {
        let apps = mac(
            &["Zed", "Terminal", "Finder", "Safari", "Chrome"],
            &["Chrome"],
        );
        let mut item = repo();
        item.kind = kind::GROUP.to_string();
        assert_eq!(labels(&item, &apps)[0], "Open in Finder");
        item.kind = kind::FILE.to_string();
        assert_eq!(labels(&item, &apps), ["Open in Zed", "Show in Finder"]);
        // A repo that is only on GitHub.
        item.kind = kind::REPO.to_string();
        item.path = None;
        item.url = Some("https://github.com/acorn/ferry".to_string());
        item.site = Some(Site {
            url: "https://ferry.example".to_string(),
            trusted: false,
        });
        assert_eq!(
            labels(&item, &apps),
            ["Open website in Chrome", "Open page in Chrome"]
        );
        let settings = Settings {
            first: vec!["safari".to_string()],
            ..Settings::default()
        };
        let named = order(mac(&["Safari", "Chrome"], &["Chrome"]), &settings);
        assert!(labels(&item, &named).contains(&"Open page in Safari".to_string()));
        item.url = Some("file:///etc".to_string());
        item.site = None;
        assert!(labels(&item, &apps).is_empty());
    }

    #[test]
    fn apps_get_the_folder_in_their_own_way() {
        let apps = mac(&["kitty", "Zed", "Finder"], &[]);
        let args = |item: &Item, id: &str| match effect(item, id, &apps) {
            Ok(Effect::Launch { program, args, .. }) => {
                assert_eq!(program, "/usr/bin/open");
                args.join(" ")
            }
            other => panic!("a launch: {other:?}"),
        };
        let mut item = repo();
        assert_eq!(args(&item, "path:dev.zed.Zed"), "-a / /");
        assert_eq!(
            args(&item, "path:net.kovidgoyal.kitty"),
            "-n -a / --args --directory /"
        );
        item.kind = kind::FILE.to_string();
        assert_eq!(args(&item, "path:com.apple.finder"), "-R /");
        item.path = Some("/no/such/folder".to_string());
        let problem = effect(&item, "path:dev.zed.Zed", &apps).expect_err("it is gone");
        assert!(problem.to_string().contains("/no/such/folder"));
        assert!(effect(&item, "page:dev.zed.Zed", &apps).is_err());
    }

    #[test]
    fn this_mac_has_a_finder_and_a_terminal() {
        let folder = tempfile::tempdir().expect("a folder");
        let place = |name: &str| folder.path().join(name);
        let new = || {
            let mac = crate::world::Mac::at(
                place("home"),
                place("config"),
                place("user"),
                place("cache"),
            );
            Apps::new(Arc::new(mac))
        };
        let has = |apps: &Apps, label: &str| {
            let found = apps.actions(&repo());
            found.iter().any(|action| action.label == label)
        };
        let apps = new();
        assert!(apps.actions(&repo()).is_empty(), "nobody asked macOS yet");
        let look = apps.look(&repo()).expect("there is something to ask");
        assert!(apps.look(&repo()).is_none(), "one question is enough");
        assert!(look(), "there is news");
        assert!(apps.look(&repo()).is_none(), "it is fresh");
        for label in ["Open in Finder", "Open in Terminal"] {
            assert!(has(&apps, label), "{label}");
        }
        assert_eq!(find("no.such.app"), None);
        // The next start knows them before anyone asks.
        let next = new();
        assert!(has(&next, "Open in Finder"));
        assert!(!next.look(&repo()).expect("the list is old")());
        let bad = json!({ "frist": [] });
        assert!(apps.configure(&bad).is_err());
        let settings = json!({ "first": ["Finder", "Calculator"], "hide": ["Terminal"] });
        apps.configure(&settings).expect("valid");
        assert_eq!(apps.actions(&repo())[0].label, "Open in Finder");
        assert!(!has(&apps, "Open in Terminal"), "this needs no look");
        assert!(apps.look(&repo()).expect("one app is new")());
        assert!(has(&apps, "Open in Calculator"));
    }
}
