//! The scripts of the shell, the release and the installer, away from GitHub
//! and from the files of the user.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tempfile::{tempdir, TempDir};

fn root() -> PathBuf {
    let cli = Path::new(env!("CARGO_MANIFEST_DIR"));
    cli.join("../..").canonicalize().unwrap()
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).trim_end().to_owned()
}

fn program(path: &Path, script: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, script).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

/// A repo with a remote, and stand-ins for programs in `bin`.
struct Desk(TempDir);

impl Desk {
    fn new() -> Self {
        let desk = Self(tempdir().unwrap());
        fs::create_dir(desk.path("bin")).unwrap();
        // kitshn has its checkouts below "Application Support".
        std::os::unix::fs::symlink(root(), desk.path("a checkout")).unwrap();
        desk
    }
    /// The remote has v1.2.0 and one change after it.
    fn released() -> Self {
        let desk = Self::new();
        desk.ok("git init -q --bare -b main remote.git && git init -q -b main work");
        fs::write(desk.path("work/Cargo.toml"), "version = \"1.2.0\"\n").unwrap();
        desk.ok("cd work && git remote add origin ../remote.git && git add . \
             && git commit -qm 'feat: start' && git tag v1.2.0 && echo tide > code \
             && git add . && git commit -qm 'fix: tide' && git push -q origin main v1.2.0");
        desk
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
    fn run(&self, script: &str) -> Output {
        // The usual folders last: the fence of mac-build.sh has better ones.
        let path = std::env::var("PATH").unwrap_or_default();
        let path = format!("{}:{path}:/usr/bin:/bin", self.path("bin").display());
        let mut command = Command::new("/bin/bash");
        for name in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{name}_NAME"), "Test");
            command.env(format!("GIT_{name}_EMAIL"), "test@example.invalid");
        }
        command
            .args(["-c", script])
            .current_dir(self.0.path())
            .env("PATH", path)
            .env("ROOT", self.path("a checkout"))
            .env("S", self.path("a checkout/.github/scripts"))
            .env("HOME", self.0.path())
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GITHUB_OUTPUT")
            .output()
            .unwrap()
    }
    fn ok(&self, script: &str) -> String {
        let out = self.run(script);
        assert!(out.status.success(), "{script}\n{}", text(&out.stderr));
        text(&out.stdout)
    }
    fn fails(&self, script: &str) -> String {
        let out = self.run(script);
        assert!(!out.status.success(), "{script}\n{}", text(&out.stdout));
        text(&out.stderr)
    }
}

const BUMP: &str = "cd work && bash \"$S/bump-version.sh\" navgator";

#[test]
fn a_version_and_its_tag_arrive_together_or_not_at_all() {
    let desk = Desk::released();
    let hook = desk.path("remote.git/hooks/update");
    program(&hook, "#!/bin/sh\ncase $1 in refs/tags/*) exit 1 ;; esac\n");
    let before = desk.ok("git -C remote.git rev-parse main");
    desk.fails(BUMP);
    assert_eq!(desk.ok("git -C remote.git rev-parse main"), before);
    fs::remove_file(hook).unwrap();
    desk.ok("git clone -q remote.git again && cd again && bash \"$S/bump-version.sh\" navgator");
    assert_eq!(
        desk.ok("git -C remote.git rev-parse main"),
        desk.ok("git -C remote.git rev-parse v1.2.1")
    );
}

#[test]
fn a_version_that_was_set_by_hand_gets_only_its_tag() {
    let desk = Desk::released();
    desk.ok("cd work && echo 'version = \"2.0.0\"' > Cargo.toml && git commit -qam 'feat: reef' \
         && git push -q origin main");
    let before = desk.ok("git -C remote.git rev-parse main");
    desk.ok(BUMP);
    assert_eq!(
        desk.ok("git -C remote.git rev-parse main v2.0.0^{}"),
        format!("{before}\n{before}")
    );
}

#[test]
fn other_tags_are_no_releases() {
    let desk = Desk::released();
    desk.ok(
        "cd work && for tag in version-test v9 v1.2.4-rc.1 v1.2.3.4 v01.3.0; do git tag $tag; done",
    );
    let notes = desk.ok("cd work && git tag v1.2.1 && bash \"$S/release-notes.sh\" v1.2.1");
    assert!(notes.contains("Changes since v1.2.0."), "{notes}");
    desk.ok("cd work && git tag -d v1.2.1");
    let said = desk.ok(BUMP);
    assert!(said.contains("version=1.2.1"), "{said}");
}

#[test]
fn only_the_tag_of_its_own_version_is_built() {
    let desk = Desk::released();
    let check =
        |tag: &str| format!("cd work && . \"$S/release-tags.sh\" && check_release_tag {tag}");
    desk.ok(&check("v1.2.0"));
    for tag in ["v1.2.0-rc.1", "version-test", "v1.2", "1.2.0", "v1.2.1", "''"] {
        assert!(!desk.fails(&check(tag)).is_empty(), "{tag}");
    }
}

/// `gh` for the checks of one commit. `web` and `main` are what the browser
/// build and the Mac say.
fn checks(desk: &Desk, web: &str, main: &str) {
    let run = |id: u32, name: &str, state: &str| {
        let (status, end) = match state {
            "running" => ("in_progress", "null".to_string()),
            end => ("completed", format!("\"{end}\"")),
        };
        format!("{{\"id\":{id},\"name\":\"{name}\",\"status\":\"{status}\",\"conclusion\":{end}}}")
    };
    let mut runs = vec![run(1, "web / build", "cancelled"), run(2, "test at GitHub", "skipped")];
    for (id, name, state) in [(3, "web / build", web), (4, "kitshn / main", main)] {
        if !state.is_empty() {
            runs.push(run(id, name, state));
        }
    }
    if web.is_empty() {
        runs.remove(0);
    }
    fs::write(desk.path("checks.json"), format!("{{\"check_runs\":[{}]}}", runs.join(",")))
        .unwrap();
    // It understands `gh api [--paginate] ADDRESS --jq PROGRAM`.
    program(
        &desk.path("bin/gh"),
        "#!/bin/bash\nwhile [ $# -gt 1 ]; do [ \"$1\" != --jq ] || exec /usr/bin/jq -r \"$2\" \"$HOME/checks.json\"; shift; done\nexit 9\n",
    );
}

/// What the end of the Mac starts, and what the end of the browser build does.
const AFTER_MAC: &str = "\"web / build\" \"kitshn / main?\"";
const AFTER_WEB: &str = "\"web / build\" \"kitshn / main\"";
const VERSION: &str = "cd work && GITHUB_REPOSITORY=acorn/ferry SHA=${SHA:-$(git rev-parse HEAD)} bash \"$S/make-version.sh\"";

#[test]
fn a_version_needs_the_mac_and_the_browser_build() {
    let cases = [
        (AFTER_MAC, "success", "success", Some(true)),
        (AFTER_WEB, "success", "success", Some(true)),
        // GitHub can show the end of the Mac a moment after kitshn knows it.
        (AFTER_MAC, "success", "running", Some(true)),
        // The one that ends last starts it again.
        (AFTER_MAC, "running", "success", Some(false)),
        (AFTER_MAC, "", "success", Some(false)),
        (AFTER_WEB, "success", "running", Some(false)),
        (AFTER_WEB, "success", "", Some(false)),
        (AFTER_MAC, "failure", "success", None),
        (AFTER_MAC, "cancelled", "success", None),
        (AFTER_WEB, "success", "failure", None),
        // Somebody started it by hand.
        (AFTER_MAC, "success", "failure", None),
    ];
    let try_one = |(after, web, main, made): (&str, &str, &str, Option<bool>)| {
        let desk = Desk::released();
        checks(&desk, web, main);
        let out = desk.run(&format!("{VERSION} {after}"));
        let said = format!("{web} {main}: {}{}", text(&out.stdout), text(&out.stderr));
        assert_eq!(out.status.success(), made.is_some(), "{said}");
        let tags = desk.ok("git -C remote.git tag");
        assert_eq!(tags.contains("v1.2.1"), made == Some(true), "{said}");
    };
    std::thread::scope(|scope| {
        for case in cases {
            scope.spawn(move || try_one(case));
        }
    });
}

#[test]
fn nothing_new_makes_no_version() {
    // No check would let it pass, so it has to stop before it asks.
    let desk = Desk::released();
    checks(&desk, "failure", "failure");
    desk.ok(&format!("SHA=older; {VERSION} {AFTER_WEB}"));
    desk.ok("cd work && git tag -d v1.2.0 && git tag v1.2.0 && git tag version-test");
    desk.ok(&format!("{VERSION} {AFTER_WEB}"));
    desk.ok("cd work && mkdir site && echo tide > site/page.js && git add . && git commit -qm 'docs: page'");
    desk.ok(&format!("{VERSION} {AFTER_WEB}"));
    assert_eq!(desk.ok("git -C remote.git tag"), "v1.2.0");
}

/// `gh` for releases, with a folder for each one: its files, and `state`.
const GH: &str = r#"#!/bin/bash
set -eu
[ "$1" = release ]
what="$2" all="$HOME/releases"
shift 2
echo "$what $*" >>"$HOME/log"
mkdir -p "$all"
case "$what" in
list)
    for one in "$all"/*; do
        [ -d "$one" ] || continue
        . "$one/state"
        echo "{\"tagName\":\"${one##*/}\",\"isDraft\":$draft,\"isPrerelease\":$pre,\"isLatest\":$latest}"
    done | jq -sc .
    ;;
view)
    for file in "$all/$1/files"/*; do
        [ -f "$file" ] || continue
        state=uploaded
        [ -s "$file" ] || state=starter
        echo "{\"name\":\"${file##*/}\",\"state\":\"$state\"}"
    done | jq -sc '{assets: .}' | jq -r "${@: -1}"
    ;;
create | upload | edit)
    tag="$1"
    shift
    [ "$what" != create ] || mkdir "$all/$tag" "$all/$tag/files"
    draft=false pre=false latest=false
    [ "$what" = create ] || . "$all/$tag/state"
    while [ $# -gt 0 ]; do
        case "$1" in
        --title | --notes-file) shift ;;
        --latest | --latest=true) latest=true ;;
        --latest=false) latest=false ;;
        --draft=false) draft=false ;;
        --prerelease=false) pre=false ;;
        --clobber) ;;
        -*) exit 9 ;;
        *)
            [ ! -e "$HOME/refuse" ] || exit 1
            cp "$1" "$all/$tag/files/"
            ;;
        esac
        shift
    done
    echo "draft=$draft pre=$pre latest=$latest" >"$all/$tag/state"
    ;;
esac
"#;

const PUBLISH: &str =
    "cd work && bash \"$S/publish-release.sh\" v1.2.0 ../dist/one.tar.gz ../dist/two.zip";

fn shop() -> Desk {
    let desk = Desk::released();
    program(&desk.path("bin/gh"), GH);
    desk.ok("mkdir dist && echo one > dist/one.tar.gz && echo two > dist/two.zip");
    desk
}

#[test]
fn a_release_that_stopped_half_way_is_finished() {
    let whole = "one.tar.gz\ntwo.zip";
    let files = "ls releases/v1.2.0/files";
    let state = "cat releases/v1.2.0/state";
    let public = "draft=false pre=false latest=true";
    let begun = "mkdir -p releases/v1.2.0/files && echo draft=false pre=true latest=false > releases/v1.2.0/state";
    let cases = [
        "true".to_owned(),
        begun.to_owned(),
        // One file is whole, and the other one has no content yet.
        format!("{begun} && echo mac > releases/v1.2.0/files/one.tar.gz && : > releases/v1.2.0/files/two.zip"),
        format!("{begun} && cp dist/* releases/v1.2.0/files"),
    ];
    let finish = |before: &str| {
        let desk = shop();
        desk.ok(before);
        desk.ok(PUBLISH);
        assert_eq!(desk.ok(files), whole, "{before}");
        assert_eq!(desk.ok(state), public, "{before}");
        assert_eq!(desk.ok("cat releases/v1.2.0/files/two.zip"), "two");
        // Once more changes nothing, and what somebody may have stays.
        desk.ok("rm log");
        desk.ok(PUBLISH);
        let log = desk.ok("cat log");
        let reads = |line: &str| line.starts_with("list ") || line.starts_with("view ");
        assert!(log.lines().all(reads), "{log}");
    };
    std::thread::scope(|scope| {
        for before in cases {
            scope.spawn(move || finish(&before));
        }
    });
    let desk = shop();
    desk.ok(&format!("{begun} && echo mac > releases/v1.2.0/files/one.tar.gz && touch refuse"));
    desk.fails(PUBLISH);
    assert!(desk.ok(state).contains("pre=true"), "it is not whole");
}

#[test]
fn an_older_release_never_becomes_the_latest() {
    let desk = shop();
    desk.ok("mkdir -p releases/v1.10.0/files && echo draft=false pre=false latest=true > releases/v1.10.0/state");
    desk.ok(PUBLISH);
    assert_eq!(desk.ok("cat releases/v1.2.0/state"), "draft=false pre=false latest=false");
}

// spec: docs/specs/command-line.md#9
#[test]
fn the_shell_goes_to_exactly_what_was_picked() {
    let desk = Desk::new();
    // The line editor is only there in a real terminal.
    let script = r#"
zle() { [[ $1 == accept-line ]] && accepted=1; return 0 }
navgator() { print -r -- "$@" >>asked; printf '%s\n' "$answer"; return $code }
source "$ROOT/scripts/navgator.zsh"
start=$PWD
for answer in ferry $'ferry\n' $'\nferry' 'a b' "it's"; do
  mkdir -p -- $start/$answer
  answer=$start/$answer code=0 BUFFER='--fresh' accepted=
  navigate
  [[ $accepted == 1 ]] || exit 3
  eval "$BUFFER"
  [[ $PWD == $answer ]] || { print -r -- "${(qqqq)PWD} is not ${(qqqq)answer}"; exit 4 }
  cd $start
done
answer=$start/ferry code=130 BUFFER=words accepted=
navgator-create
[[ $BUFFER == words && -z $accepted ]] || exit 5
"#;
    fs::write(desk.path("go.zsh"), script).unwrap();
    desk.ok("/bin/zsh -f go.zsh >&2");
    let asked = desk.ok("cat asked");
    assert!(asked.starts_with("pick -- --fresh\n"), "{asked}");
    assert!(asked.ends_with("create -- words"), "{asked}");
}

#[test]
fn the_app_starts_at_login_from_any_folder() {
    let desk = Desk::new();
    program(
        &desk.path("bin/cargo"),
        "#!/bin/sh\n[ \"$1\" != metadata ] || echo \"{\\\"target_directory\\\":\\\"$HOME/target\\\"}\"\n",
    );
    desk.ok("mkdir -p target/release && cp /usr/bin/true target/release/navgator-app");
    let agent = "Library/LaunchAgents/com.yarden-zamir.navgator.plist";
    let install = |folder: &str| {
        desk.ok(&format!(
            "NAVGATOR_APP_DIR=\"$HOME/{folder}\" \"$ROOT/scripts/install-app.sh\" --login --no-start"
        ))
    };
    for folder in ["R&D <new>", "Apps"] {
        install(folder);
        desk.ok(&format!("plutil -lint {agent}"));
        let read = |key: &str| desk.ok(&format!("plutil -extract {key} raw {agent}"));
        let app = desk.path(folder).join("Navgator.app");
        assert_eq!(read("ProgramArguments"), "5");
        assert_eq!(read("ProgramArguments.0"), "/usr/bin/open");
        assert_eq!(read("ProgramArguments.2"), app.to_str().unwrap());
        assert_eq!(read("ProgramArguments.4"), "start");
        assert_eq!(read("RunAtLoad"), "true");
        assert!(app.join("Contents/MacOS/navgator-app").exists());
    }

    // It waits for the app that it replaces, and for no other copy.
    program(&desk.path("bin/pgrep"), "#!/bin/sh\necho 7\n");
    program(&desk.path("bin/sleep"), "#!/bin/sh\n");
    let runs = |folder: &str| {
        let app = desk.path(folder).join("Navgator.app/Contents/MacOS/navgator-app");
        program(&desk.path("bin/ps"), &format!("#!/bin/sh\necho '{}'\n", app.display()));
    };
    runs("R&D <new>");
    // The old one is broken. That stops no update.
    let old = desk.path("Apps/Navgator.app/Contents/MacOS/navgator-app");
    program(&old, "#!/bin/sh\nexit 1\n");
    install("Apps");
    assert!(!fs::read(&old).unwrap().starts_with(b"#!"), "the new one is there");
    runs("Apps");
    let why = desk.fails("NAVGATOR_APP_DIR=\"$HOME/Apps\" \"$ROOT/scripts/install-app.sh\"");
    assert!(why.contains("still runs"), "{why}");
}

/// Homebrew builds from a copy of these files, and nobody sees it fail here.
#[test]
fn homebrew_finds_what_it_builds() {
    let formula = fs::read_to_string(root().join(".homebrew/navgator.rb")).unwrap();
    let part = |before: &str| {
        let (_, rest) = formula.split_once(before).unwrap_or_else(|| panic!("no {before}"));
        root().join(rest.split('"').next().unwrap())
    };
    let package = fs::read_to_string(part("path: \"").join("Cargo.toml")).unwrap();
    assert!(package.contains("name = \"navgator\""), "it makes the command");
    assert!(part("pkgshare.install \"").is_file());
}

/// A Mac for `mac-build.sh`, up to the moment when the build starts: `mktemp`
/// then ends it with 9. Each `sleep` counts, and `later` runs in the third one.
fn mac(later: &str) -> Desk {
    let desk = Desk::new();
    let fake = |name: &str, script: &str| {
        program(&desk.path("bin").join(name), &format!("#!/bin/bash\n{script}\n"));
    };
    fake("uname", "echo arm64");
    fake("sysctl", "echo 10");
    fake("ps", "cat \"$HOME/ps\"");
    fake("pmset", "cat \"$HOME/power\"");
    fake("ioreg", "echo \"\\\"AppleClamshellState\\\" = $(cat \"$HOME/lid\")\"");
    fake("caffeinate", "echo \"$*\" >\"$HOME/awake\"; exec /bin/sleep 60");
    fake("git", "[ \"$1\" != log ] || cat \"$HOME/subject\"");
    fake("mktemp", "exit 9");
    fake(
        "sleep",
        &format!(
            "echo \"$1\" >>\"$HOME/slept\"\n[ \"$(grep -c . \"$HOME/slept\")\" != 3 ] || {{ {later}; }}"
        ),
    );
    desk.ok("echo ' 0 100.0' >ps; echo \"Now drawing from 'AC Power'\" >power; echo No >lid; echo 'fix: tide' >subject; : >slept");
    desk.ok("mkdir -p Library/Caches/navgator-build");
    desk
}

/// The exit code, what kitshn shows, and what it printed.
fn mac_build(desk: &Desk, before: &str) -> (i32, String, String) {
    let out = desk.run(&format!(
        ": >why; export KITSHN_WHY=\"$HOME/why\"; {} \"$ROOT/scripts/mac-build.sh\" checks",
        before
    ));
    let said = format!("{}\n{}", text(&out.stdout), text(&out.stderr));
    (out.status.code().unwrap_or(-1), desk.ok("cat why"), said)
}

const PULL_REQUEST: &str = "KITSHN_PR=7";
const MAIN: &str = "KITSHN_BRANCH=main";
const LOW: &str = "printf \"Now drawing from 'Battery Power'\\n -InternalBattery-0 (id=1)\\t29%%; discharging\\n\" >\"$HOME/power\"";

#[test]
fn busy_processors_get_a_moment() {
    // The other work ends.
    let desk = mac("echo ' 0 100.0' >\"$HOME/ps\"");
    desk.ok("printf ' 0 500.0\\n-5 300.0\\n' >ps");
    let (code, _, said) = mac_build(&desk, PULL_REQUEST);
    assert_eq!(code, 9, "{said}");
    assert_eq!(said.matches("Its processors are busy (8 of 10").count(), 1, "{said}");
    assert_eq!(desk.ok("cat slept"), "30\n30\n30");
    assert_eq!(desk.ok("cat awake"), "-i -t 2700");
    assert!(!said.contains("Terminated"), "{said}");

    // Builds that give way are no work of the owner.
    let desk = mac("true");
    desk.ok("printf '10 900.0\\n19 900.0\\n 0 100.0\\n' >ps");
    let (code, _, said) = mac_build(&desk, PULL_REQUEST);
    assert_eq!((code, desk.ok("cat slept").as_str()), (9, ""), "{said}");
}

#[test]
fn a_mac_that_stays_busy_builds_with_fewer_jobs() {
    let desk = mac("true");
    desk.ok("echo ' 0 900.0' >ps");
    let (code, _, said) = mac_build(&desk, MAIN);
    assert_eq!((code, desk.ok("grep -c . slept").as_str()), (9, "10"), "{said}");
    assert!(said.contains("It starts after 5 minutes in line, with 3 jobs"), "{said}");
    assert_eq!(desk.ok("cat awake"), "-i -t 5400");
}

#[test]
fn a_line_that_does_not_move_ends_at_github() {
    let desk = mac("true");
    let before = format!("{} NAVGATOR_LONGEST_WAIT=120 {MAIN}", hold("lock"));
    let (code, why, said) = mac_build(&desk, &before);
    desk.ok("touch gone");
    assert_eq!((code, desk.ok("grep -c . slept").as_str()), (75, "4"), "{said}");
    assert_eq!(why, "It builds another commit, and it waited 2 minutes.");
    assert!(!desk.path("awake").exists(), "it keeps no Mac awake while it waits");
}

#[test]
fn what_does_not_change_soon_goes_to_github_at_once() {
    let closed = "echo Yes >lid; echo \"Now drawing from 'Battery Power' 90%\" >power";
    for (state, says) in [(closed, "lid is closed"), (LOW, "at 29%")] {
        let desk = mac("true");
        desk.ok(state);
        let (code, why, said) = mac_build(&desk, PULL_REQUEST);
        assert_eq!((code, desk.ok("cat slept").as_str()), (75, ""), "{said}");
        assert!(why.contains(says), "{why}");
    }
    // Also when it begins during the wait.
    let desk = mac(LOW);
    desk.ok("echo ' 0 900.0' >ps");
    let (code, why, _) = mac_build(&desk, PULL_REQUEST);
    assert_eq!((code, desk.ok("grep -c . slept").as_str()), (75, "3"), "{why}");
    assert!(why.contains("at 29%"), "{why}");
}

/// Somebody else has this lock until there is a file `gone`.
fn hold(name: &str) -> String {
    format!(
        "exec 5>Library/Caches/navgator-build/{name}; lockf -s -t 0 5 || exit 8; \
         (while [ -d \"$HOME\" ] && [ ! -e gone ]; do /bin/sleep 0.05; done) >/dev/null 2>&1 & exec 5>&-;"
    )
}

#[test]
fn one_build_goes_at_a_time_and_main_before_pull_requests() {
    // The third sleep lets the other one go, and waits until its lock is free.
    let end = "touch \"$HOME/gone\"; /bin/sleep 0.5";
    for (held, who, says, sleeps) in [
        ("lock", PULL_REQUEST, "It builds another commit", 3),
        ("lock", MAIN, "It builds another commit", 3),
        ("first", PULL_REQUEST, "A check of main or a release goes first", 3),
        ("first", MAIN, "It starts after 0 minutes", 0),
    ] {
        let desk = mac(end);
        let (code, _, said) = mac_build(&desk, &format!("{} {who}", hold(held)));
        desk.ok("touch gone");
        assert_eq!(code, 9, "{held} {who}: {said}");
        assert!(said.contains(says), "{held} {who}: {said}");
        assert_eq!(desk.ok("cat slept").lines().count(), sleeps, "{held} {who}: {said}");
    }
}

#[test]
fn a_build_that_hangs_ends_as_failed() {
    let desk = mac("true");
    program(&desk.path("bin/mktemp"), "#!/bin/bash\ntouch \"$HOME/hangs\"\n/bin/sleep 300\n");
    let clock = "#!/bin/bash\nuntil [ -e \"$HOME/hangs\" ]; do /bin/sleep 0.05; done\n";
    program(&desk.path("bin/caffeinate"), clock);
    let start = std::time::Instant::now();
    let (code, why, said) = mac_build(&desk, PULL_REQUEST);
    assert!(start.elapsed().as_secs() < 60, "{said}");
    assert!(![0, 75].contains(&code), "{code}: {said}");
    assert_eq!(why, "The build took more than 45 minutes.");
}

#[test]
fn a_new_version_waits_for_nothing() {
    let desk = mac("true");
    desk.ok("echo 'chore: release navgator 1.2.0' >subject; echo ' 0 900.0' >ps");
    let (code, _, said) = mac_build(&desk, MAIN);
    assert_eq!((code, desk.ok("cat slept").as_str()), (0, ""), "{said}");
}
