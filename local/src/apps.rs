//! "Open in ..." with the apps that this Mac has.

use crate::{address, files::paths};
use navgator_core::{
    item::{kind, Icon, Item},
    plugin::{Action, Effect, Info, Look, Outcome, Plugin, Sink, Step, Values},
    problem::Problem,
    sync::Held,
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
    sync::{Arc, Mutex},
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

/// Bundle ids, what people call the apps, and the usual order. The editor that
/// opens source files in Finder goes first.
const APPS: &[(Role, &[(&str, &str)])] = &[
    (
        Role::Editor,
        &[
            ("dev.zed.Zed", "Zed"),
            ("com.todesktop.230313mzl4w4u92", "Cursor"),
            ("com.microsoft.VSCode", "VS Code"),
            ("com.microsoft.VSCodeInsiders", "VS Code Insiders"),
            ("com.vscodium", "VSCodium"),
            ("com.exafunction.windsurf", "Windsurf"),
            ("dev.zed.Zed-Preview", "Zed Preview"),
            ("com.sublimetext.4", "Sublime Text"),
            ("com.jetbrains.intellij", "IntelliJ IDEA"),
            ("com.jetbrains.intellij.ce", "IntelliJ IDEA CE"),
            ("com.jetbrains.WebStorm", "WebStorm"),
            ("com.jetbrains.pycharm", "PyCharm"),
            ("com.jetbrains.pycharm.ce", "PyCharm CE"),
            ("com.jetbrains.rustrover", "RustRover"),
            ("com.jetbrains.goland", "GoLand"),
            ("com.jetbrains.rider", "Rider"),
            ("com.jetbrains.CLion", "CLion"),
            ("com.jetbrains.PhpStorm", "PhpStorm"),
            ("com.jetbrains.rubymine", "RubyMine"),
            ("com.google.android.studio", "Android Studio"),
            ("com.panic.Nova", "Nova"),
            ("com.macromates.TextMate", "TextMate"),
            ("com.barebones.bbedit", "BBEdit"),
            ("org.vim.MacVim", "MacVim"),
            ("com.neovide.neovide", "Neovide"),
            ("com.apple.dt.Xcode", "Xcode"),
        ],
    ),
    (
        Role::Terminal,
        &[
            ("com.mitchellh.ghostty", "Ghostty"),
            ("com.googlecode.iterm2", "iTerm"),
            ("dev.warp.Warp-Stable", "Warp"),
            ("net.kovidgoyal.kitty", "kitty"),
            ("com.github.wez.wezterm", "WezTerm"),
            ("org.alacritty", "Alacritty"),
            ("com.apple.Terminal", "Terminal"),
        ],
    ),
    (Role::Finder, &[("com.apple.finder", "Finder"), ("com.cocoatech.PathFinder", "Path Finder")]),
    (
        Role::Git,
        &[
            ("com.DanPristupov.Fork", "Fork"),
            ("com.fournova.Tower3", "Tower"),
            ("com.github.GitHubClient", "GitHub Desktop"),
            ("com.sublimemerge", "Sublime Merge"),
            ("com.axosoft.gitkraken", "GitKraken"),
            ("com.torusknot.SourceTreeNotMAS", "Sourcetree"),
        ],
    ),
    (
        Role::Browser,
        &[
            ("com.apple.Safari", "Safari"),
            ("com.google.Chrome", "Chrome"),
            ("company.thebrowser.Browser", "Arc"),
            ("app.zen-browser.zen", "Zen"),
            ("org.mozilla.firefox", "Firefox"),
            ("com.brave.Browser", "Brave"),
            ("com.microsoft.edgemac", "Edge"),
            ("com.vivaldi.Vivaldi", "Vivaldi"),
        ],
    ),
];

/// What stands before the folder for an app that takes it as an argument, to a
/// new copy of the app. All others get it as a document, as from Finder.
fn arguments(id: &str) -> Option<&'static [&'static str]> {
    Some(match id {
        "net.kovidgoyal.kitty" => &["--directory"],
        "com.github.wez.wezterm" => &["start", "--cwd"],
        "org.alacritty" => &["--working-directory"],
        _ => return None,
    })
}

/// The path as the user writes it: `~` is the home folder.
pub(crate) fn full_path(path: &str) -> PathBuf {
    paths::full(path).unwrap_or_else(|| PathBuf::from(path))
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

/// An app of this Mac. The cache has a list of them, without the names of the
/// parts.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Found {
    /// Its bundle id, or the word in the settings.
    id: String,
    name: String,
    path: PathBuf,
    /// What macOS opens source files or addresses with.
    usual: bool,
    /// The settings put it before the others.
    #[serde(skip)]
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
        let mut found = Vec::<Found>::new();
        for (role, apps) in APPS {
            found.extend(apps.iter().filter_map(|(id, name)| {
                let path = find(id)?;
                // Xcode opens source files until the user says otherwise, so
                // that says nothing about the user.
                let usual = match role {
                    Role::Editor => Some(&path) == editor.as_ref() && *name != "Xcode",
                    Role::Browser => Some(&path) == browser.as_ref(),
                    _ => false,
                };
                let (id, name) = (id.to_string(), name.to_string());
                Some(Found { id, name, path, usual, first: false })
            }));
        }
        for wanted in &settings.first {
            if !found.iter().any(|app| app.is(wanted)) {
                found.extend(find(wanted).map(|path| {
                    let name = path.file_stem().map(|name| name.to_string_lossy().into_owned());
                    let name = name.unwrap_or_else(|| wanted.clone());
                    Found { id: wanted.clone(), name, path, usual: false, first: false }
                }));
            }
        }
        found
    })
}

fn order(mut found: Vec<Found>, settings: &Settings) -> Vec<Found> {
    found.retain(|app| !settings.hide.iter().any(|name| app.is(name)));
    // The sort is stable, so the order of the table stays inside each part.
    found.sort_by_cached_key(|app| {
        let first = settings.first.iter().position(|name| app.is(name));
        (first.unwrap_or(usize::MAX), !app.usual)
    });
    for app in &mut found {
        app.first = settings.first.iter().any(|name| app.is(name));
    }
    found
}

impl Found {
    fn role(&self) -> Role {
        let known = |(_, apps): &&(Role, &[(&str, &str)])| apps.iter().any(|app| app.0 == self.id);
        APPS.iter().find(known).map_or(Role::Other, |(role, _)| *role)
    }

    fn is(&self, name: &str) -> bool {
        let stem = self.path.file_stem().and_then(|stem| stem.to_str());
        [Some(self.id.as_str()), Some(&self.name), stem]
            .into_iter()
            .flatten()
            .any(|have| have.eq_ignore_ascii_case(name.trim_end_matches(".app")))
    }

    fn open(&self, what: &str) -> Effect {
        let path = self.path.to_string_lossy();
        match arguments(&self.id) {
            None => launch(&["-a", &path, what]),
            Some(before) => launch(&[&["-n", "-a", &path, "--args"], before, &[what]].concat()),
        }
    }
}

fn launch(args: &[&str]) -> Effect {
    let args = args.iter().map(ToString::to_string).collect();
    Effect::Launch { program: "/usr/bin/open".to_string(), args, folder: None }
}

/// The last list, for the start of the app. The path of an app says nothing
/// about the user, but the cache is for them alone anyway.
const LIST: &str = "apps.json";

#[derive(Default)]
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

/// Ask macOS with `look`, and keep the answer. Whether it is another one.
fn look_again(
    world: &dyn World,
    state: &Mutex<State>,
    look: impl Fn(&Settings) -> Vec<Found>,
) -> bool {
    let mut settings = state.held().settings.clone();
    let (list, news) = loop {
        let found = look(&settings);
        let mut state = state.held();
        // Other settings can name another app, and nobody else looks now.
        if state.settings != settings {
            settings = state.settings.clone();
            continue;
        }
        let news = state.apps != found;
        state.apps.clone_from(&found);
        state.looked = Some(Instant::now());
        state.looking = false;
        break (found, news);
    };
    let list = list.iter().map(|app| (&app.id, &app.name, &app.path, app.usual));
    // Without the file, the next start only knows less for a moment.
    if let Ok(text) = serde_json::to_string(&list.collect::<Vec<_>>()) {
        let _ = world.write(Place::Cache, LIST, &text);
    }
    news
}

impl Apps {
    pub fn new(world: Arc<dyn World>) -> Self {
        let text = world.read(Place::Cache, LIST).ok().flatten();
        let apps = text.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default();
        Self { world, state: Arc::new(Mutex::new(State { apps, ..State::default() })) }
    }

    fn apps(&self) -> Vec<Found> {
        let state = self.state.held();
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
    let mut add = |what: &str, label: String, app: &Found, rank: i32| {
        let icon = Some(Icon::App(app.path.to_string_lossy().into_owned()));
        let action = Action::new(&format!("{what}:{}", app.id), &label, "").rank(rank);
        actions.push(Action { icon, ..action });
    };
    let count = apps.len() as i32;
    for (at, app) in apps.iter().enumerate() {
        // Steps of 100 between the roles leave room for other plugins.
        let place = count - at as i32;
        let role = app.role();
        if role == Role::Browser {
            for (what, name, rank) in [("site", "website", 400), ("page", "page", 300)] {
                // One browser is enough, unless the user named more.
                if address_of(item, what).is_some() && (app.usual || app.first) {
                    let rank = if app.usual { rank + place } else { 100 + place };
                    add(what, format!("Open {name} in {}", app.name), app, rank);
                }
            }
            continue;
        }
        if item.path.is_none() {
            continue;
        }
        let file = item.kind == kind::FILE;
        let rank = match (role, item.kind.as_str()) {
            // A folder of repos is something to look around in.
            _ if app.first => 900,
            (Role::Finder, kind::GROUP) => 850,
            (Role::Other | Role::Editor, _) => 800,
            (Role::Terminal, _) if !file => 700,
            (Role::Finder, _) => 600,
            (Role::Git, kind::REPO | kind::WORKTREE) => 500,
            _ => continue,
        };
        let verb = if role == Role::Finder && file { "Show" } else { "Open" };
        add("path", format!("{verb} in {}", app.name), app, rank + place);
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
        return address_of(item, what).map(|url| app.open(url)).ok_or_else(missing);
    }
    let path = item.path.as_deref().ok_or_else(missing)?;
    if !Path::new(path).exists() {
        return Err(Problem::new(format!("Cannot open {}", item.name))
            .because(format!("{path} is not there any more")));
    }
    Ok(if app.id == "com.apple.finder" && item.kind == kind::FILE {
        launch(&["-R", path])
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
        let settings = Option::<Settings>::deserialize(settings).map_err(|error| {
            Problem::new("The settings of the apps have a mistake").because(error)
        })?;
        let settings = settings.unwrap_or_default();
        let mut state = self.state.held();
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
        let mut state = self.state.held();
        let fresh = state.looked.is_some_and(|at| at.elapsed() < FRESH);
        if fresh || state.looking {
            return None;
        }
        state.looking = true;
        let (world, state) = (Arc::clone(&self.world), Arc::clone(&self.state));
        Some(Box::new(move || look_again(&*world, &state, look)))
    }

    fn run(&self, item: Option<&Item>, action: &str, _: &Values, sink: Sink<Step>) {
        if self.state.held().apps.is_empty() {
            look_again(&*self.world, &self.state, look);
        }
        let effect = item
            .ok_or_else(|| Problem::new("There is nothing to open"))
            .and_then(|item| effect(item, action, &self.apps()));
        sink.finish(effect.map(|effect| Outcome::default().then(effect)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use navgator_core::item::{ItemId, Site};

    fn mac(names: &[&str], usual: &[&str]) -> Vec<Found> {
        APPS.iter()
            .flat_map(|(_, apps)| apps.iter())
            .filter(|(_, name)| names.contains(name))
            .map(|(id, name)| Found {
                id: id.to_string(),
                name: name.to_string(),
                // It exists, which is all that opening asks for.
                path: "/".into(),
                usual: usual.contains(name),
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
        let state = Mutex::new(State { looking: true, ..State::default() });
        let looks = Cell::new(0);
        let news = look_again(&world, &state, |settings| {
            looks.set(looks.get() + 1);
            if looks.get() == 1 {
                state.held().settings.first = vec!["zed".to_string()];
            }
            let zed = settings.first.contains(&"zed".to_string());
            mac(if zed { &["Zed"] } else { &["Kitty"] }, &[])
        });
        let state = state.held();
        assert!(news && state.looked.is_some() && !state.looking);
        assert_eq!((looks.get(), state.apps[0].name.as_str()), (2, "Zed"));
    }

    #[test]
    fn the_editor_comes_first_and_the_user_decides() {
        let all = ["Zed", "VS Code", "Kitty", "Terminal", "Finder", "Safari", "Fork"];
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
        assert_eq!(labels(&repo(), &apps), ["Open in Zed", "Open in Finder", "Open in VS Code"]);
    }

    #[test]
    fn each_kind_of_item_has_what_fits() {
        let apps = mac(&["Zed", "Terminal", "Finder", "Safari", "Chrome"], &["Chrome"]);
        let mut item = repo();
        item.kind = kind::GROUP.to_string();
        assert_eq!(labels(&item, &apps)[0], "Open in Finder");
        item.kind = kind::FILE.to_string();
        assert_eq!(labels(&item, &apps), ["Open in Zed", "Show in Finder"]);
        // A repo that is only on GitHub.
        item.kind = kind::REPO.to_string();
        item.path = None;
        item.url = Some("https://github.com/acorn/ferry".to_string());
        item.site = Some(Site { url: "https://ferry.example".to_string(), trusted: false });
        assert_eq!(labels(&item, &apps), ["Open website in Chrome", "Open page in Chrome"]);
        let settings = Settings { first: vec!["safari".to_string()], ..Settings::default() };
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
        assert_eq!(args(&item, "path:net.kovidgoyal.kitty"), "-n -a / --args --directory /");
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
