//! "Open in ..." with the apps that this Mac has.

use crate::{address, bundles::find};
use navgator_core::{
    item::{Icon, Item},
    plugin::{self, Action, Effect, Info, Look, Plugin, Sink, Step, Suggestion, Values},
    problem::Problem,
    sync::Held,
    world::{Place, World},
};
use navgator_product::kind;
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
    Effect::launch("/usr/bin/open", args.iter().copied())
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
        // It needs nothing but the folder.
        let folder = what == "path" && !item.is_file();
        actions.push(Action { icon, folder, ..action });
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
        let file = item.is_file();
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
    Ok(if app.id == "com.apple.finder" && item.is_file() {
        launch(&["-R", path])
    } else {
        app.open(path)
    })
}

impl Plugin for Apps {
    fn info(&self) -> Info {
        let names = |title: &str, about: &str| {
            json!({
                "type": "array",
                "items": { "type": "string" },
                "default": [],
                "suggest": true,
                "title": title,
                "description": about,
            })
        };
        let info = Info::new("apps", "Open with", Some(Icon::App("com.apple.finder".to_string())))
            .about("Opens items in the editors, terminals and browsers of this Mac (found with NSWorkspace, started with /usr/bin/open)");
        Info {
            settings: Some(json!({
                "type": "object",
                "properties": {
                    "first": names("Apps that come first", "In this order. Any app that opens a folder works (open -a)."),
                    "hide": names("Apps to leave out", "They get no action here."),
                },
            })),
            ..info
        }
    }

    fn configure(&self, settings: &Value) -> Result<(), Problem> {
        let settings = plugin::settings::<Settings>("apps", settings);
        let title = || "The settings of the apps have a mistake".to_string();
        let settings = settings.map_err(|problem| Problem { title: title(), ..problem })?;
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

    fn suggest(
        &self,
        _: Option<&Item>,
        _: &str,
        field: &str,
        values: &Values,
        sink: Sink<Vec<Suggestion>>,
    ) {
        let typed = values.get(field).map(String::as_str).unwrap_or_default();
        let mut all = crate::installed::named(typed);
        if field == "hide" {
            // Nothing is gained by the others: they have no action anyway.
            let known = self.state.held().apps.clone();
            all.retain(|one| known.iter().any(|app| app.is(&one.value)));
        }
        sink.end(Ok(all));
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
        sink.finish(effect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::table;
    use navgator_core::{
        item::{ItemId, Site},
        memory::Memory,
    };
    use std::cell::Cell;

    /// A Mac with all of these. What opens files and addresses by itself is VS
    /// Code and Chrome.
    fn mac(settings: Value) -> Vec<Found> {
        let names = [
            "Zed", "VS Code", "kitty", "WezTerm", "Terminal", "Finder", "Fork", "Safari", "Chrome",
        ];
        let apps = APPS.iter().flat_map(|(_, apps)| apps.iter());
        let found = apps.filter(|(_, name)| names.contains(name)).map(|(id, name)| {
            let (id, usual) = (id.to_string(), ["VS Code", "Chrome"].contains(name));
            // It exists, which is all that opening asks for.
            Found { id, name: name.to_string(), path: "/".into(), usual, first: false }
        });
        order(found.collect(), &Settings::deserialize(settings).expect("valid"))
    }

    fn labels(item: &Item, apps: &[Found]) -> String {
        let mut all = actions(item, apps);
        all.sort_by_key(|action| -action.rank);
        all.into_iter().map(|action| action.label).collect::<Vec<_>>().join(", ")
    }

    fn here(word: &str) -> Item {
        Item { path: Some("/".to_string()), ..Item::new(ItemId::path("/"), word, "acorn") }
    }

    #[test]
    fn each_item_opens_in_what_fits_and_the_user_decides() {
        let own = json!({ "first": ["zed", "finder", "safari"], "hide": ["Fork", "terminal", "kitty", "WezTerm"] });
        // `web` is a repo that is only on GitHub, `site` has a website too.
        let item = |word: &str| match word {
            "web" | "site" | "odd" => {
                let site = Some(Site { url: "https://a.example".to_string(), trusted: false });
                let url = if word == "odd" { "file:///etc" } else { "https://github.com/acorn" };
                let site = site.filter(|_| word == "site");
                Item { path: None, url: Some(url.to_string()), site, ..here(kind::REPO) }
            }
            word => here(word),
        };
        for [word, settings, wanted] in table(
            "
            repo | usual | VS Code, Open in Zed, Open in kitty, Open in WezTerm, Open in Terminal, Open in Finder, Open in Fork
            repo | own | Zed, Open in Finder, Open in VS Code
            group | usual | Finder, Open in VS Code, Open in Zed, Open in kitty, Open in WezTerm, Open in Terminal
            file | usual | VS Code, Open in Zed, Show in Finder
            ",
        ) {
            let settings = if settings == "own" { own.clone() } else { json!({}) };
            assert_eq!(labels(&item(word), &mac(settings)), format!("Open in {wanted}"));
        }
        for (word, settings, wanted) in [
            ("site", json!({}), "Open website in Chrome, Open page in Chrome"),
            ("web", own, "Open page in Chrome, Open page in Safari"),
            ("odd", json!({}), ""),
        ] {
            assert_eq!(labels(&item(word), &mac(settings)), wanted);
        }
        let apps = mac(json!({}));
        for [word, id, args] in table(
            "
            repo | path:dev.zed.Zed | -a / /
            repo | path:net.kovidgoyal.kitty | -n -a / --args --directory /
            repo | path:com.github.wez.wezterm | -n -a / --args start --cwd /
            repo | path:com.apple.finder | -a / /
            file | path:com.apple.finder | -R /
            web | page:com.google.Chrome | -a / https://github.com/acorn
            ",
        ) {
            let wanted = Effect::launch("/usr/bin/open", args.split(' '));
            assert_eq!(effect(&item(word), id, &apps), Ok(wanted), "{id}");
        }
        let gone = Item { path: Some("/no/such".to_string()), ..here(kind::REPO) };
        let problem = effect(&gone, "path:dev.zed.Zed", &apps).expect_err("it is gone");
        assert!(problem.to_string().contains("/no/such"));
        assert!(effect(&gone, "page:dev.zed.Zed", &apps).is_err());
    }

    #[test]
    fn this_mac_is_asked_once_and_the_next_start_knows_it() {
        let world: Arc<dyn World> = Arc::new(Memory::new(|_| ()));
        let apps = Apps::new(Arc::clone(&world));
        let item = here(kind::REPO);
        let has = |apps: &Apps, label| labels(&item, &apps.apps()).contains(label);
        assert_eq!(labels(&item, &apps.apps()), "", "nobody asked macOS yet");
        let look = apps.look(&item).expect("there is something to ask");
        assert!(apps.look(&item).is_none(), "one question is enough");
        assert!(look() && apps.look(&item).is_none(), "there is news, and it is fresh");
        assert!(has(&apps, "Open in Finder") && has(&apps, "Open in Terminal"));
        let next = Apps::new(world);
        assert!(has(&next, "Open in Finder"), "before anyone asks");
        assert!(!next.look(&item).expect("the list is old")());
        let settings = json!({ "first": ["Finder", "Calculator"], "hide": ["Terminal"] });
        apps.configure(&settings).expect("valid");
        assert!(
            labels(&item, &apps.apps()).starts_with("Open in Finder") && !has(&apps, "Terminal")
        );
        assert!(apps.look(&item).expect("one app is new")() && has(&apps, "Calculator"));

        // Settings that change during a look get another one.
        let (looks, state) =
            (Cell::new(0), Mutex::new(State { looking: true, ..State::default() }));
        let look = |settings: &Settings| {
            looks.set(looks.get() + 1);
            state.held().settings.hide = vec!["zed".to_string()];
            mac(json!({ "hide": settings.hide }))
        };
        assert!(look_again(&Memory::new(|_| ()), &state, look));
        let state = state.held();
        assert!(looks.get() == 2 && state.looked.is_some() && !state.looking);
        assert!(!state.apps.iter().any(|app| app.name == "Zed"));
    }
}
