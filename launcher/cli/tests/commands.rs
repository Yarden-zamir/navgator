//! The command itself, as a person or a script types it.

use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{symlink, PermissionsExt},
        net::UnixListener,
    },
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};
use tempfile::{tempdir_in, TempDir};

/// A home folder with a config that asks for nothing.
struct Home(TempDir);

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// How fast a plugin answers says how busy this Mac is, and nothing about the
/// command, so it gets all the time that it needs.
fn patient(manifest: &Path) {
    let text = fs::read_to_string(manifest).unwrap();
    let limit = text.lines().find(|line| line.starts_with("timeout_ms"));
    let text = text.replace(limit.expect("it has a limit"), "timeout_ms = 300000");
    fs::write(manifest, text).unwrap();
}

impl Home {
    fn new() -> Self {
        // The path of a socket has 104 letters at most, and the usual folder of
        // macOS takes half of them.
        let short = |folder: &PathBuf| folder.as_os_str().len() < 48;
        let folder = Some(std::env::temp_dir()).filter(short);
        let home = Self(tempdir_in(folder.unwrap_or("/tmp".into())).unwrap());
        home.write("config/config.toml", "sources = []\nrules = []\n[look]\nsize = 12 # keep\n");
        home
    }
    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }
    fn write(&self, name: &str, text: impl AsRef<[u8]>) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    /// A shell in this home, where `navgator` is the command.
    fn shell(&self, script: &str) -> Command {
        let mut command = Command::new("/bin/sh");
        let bin = Path::new(env!("CARGO_BIN_EXE_navgator")).parent().unwrap();
        let home = self.0.path().display();
        command
            .args(["-c", script])
            .env("NAVGATOR_HOME", self.0.path())
            .env("HOME", self.0.path())
            .env("PATH", format!("{home}:{}:/usr/bin:/bin", bin.display()))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            // Never the clipboard of the user.
            .env("NAVGATOR_CLIPBOARD", self.path("clipboard"));
        command
    }
    fn exec(&self, args: &str) -> Output {
        self.shell(&format!("exec navgator {args}")).output().unwrap()
    }
    fn ok(&self, args: &str) -> String {
        let out = self.exec(args);
        assert!(out.status.success(), "{args}: {}", said(&out));
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    }
    fn json(&self, args: &str) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }
    /// What it says when it fails.
    fn fails(&self, args: &str) -> String {
        let out = self.exec(args);
        assert_eq!(out.status.code(), Some(1), "{args}");
        assert!(!out.stderr.is_empty(), "{args}");
        said(&out)
    }
    /// A new plugin that is a source. Its item is `acorn:acorn`.
    fn acorn(&self) {
        self.ok("plugin new acorn");
        patient(&self.path("config/plugins/acorn/plugin.toml"));
        self.ok("source add acorn");
    }
    /// A program that only keeps what it got.
    fn fake(&self, program: &str) {
        self.write(program, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/args\"\n/bin/cat > \"$HOME/input\"\necho active\n");
        fs::set_permissions(self.path(program), fs::Permissions::from_mode(0o755)).unwrap()
    }
    /// What went to the clipboard: each type with its text.
    fn clipboard(&self) -> Value {
        serde_json::from_str(&self.read("clipboard")).unwrap()
    }
    /// The app, which gives these answers and tells what it was asked.
    fn app(&self, answers: Vec<Value>) -> thread::JoinHandle<Vec<Value>> {
        fs::create_dir(self.path("cache")).unwrap();
        let server = UnixListener::bind(self.path("cache/app.sock")).unwrap();
        thread::spawn(move || {
            let answer = |reply: Value| {
                let (mut socket, _) = server.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&socket).read_line(&mut line).unwrap();
                writeln!(socket, "{reply}").unwrap();
                serde_json::from_str(&line).unwrap()
            };
            answers.into_iter().map(answer).collect()
        })
    }
}

const CONFIG: &str = "config/config.toml";
const MAIN: &str = "config/plugins/acorn/main.rb";
const MANIFEST: &str = "config/plugins/acorn/plugin.toml";

// spec: docs/specs/command-line.md#5
#[test]
fn config_edits_preserve_comments_and_defaults() {
    let h = Home::new();
    assert!(h.ok("config path").ends_with(CONFIG));
    h.ok("config set look.size 14");
    let before = h.read(CONFIG);
    assert!(before.contains("14 # keep"), "{before}");
    // A default needs no words.
    for (set, has) in [
        ("look.density roomy", true),
        ("look.density normal", false),
        ("list.group true", true),
        ("list.group false", false),
    ] {
        h.ok(&format!("config set {set}"));
        let (path, value) = set.split_once(' ').unwrap();
        assert_eq!(h.json(&format!("config get {path}")).to_string().trim_matches('"'), value);
        let name = path.split_once('.').unwrap().1;
        assert_eq!(h.read(CONFIG).contains(name), has, "{set}");
    }
    assert_eq!(before, h.read(CONFIG));
    h.fails("config set look.density unknown");
    h.fails("source remove 0");
    assert_eq!(before, h.read(CONFIG));
    assert_eq!(h.json("config get look.size"), 14.0);
    assert!(h.json("config schema").is_object());
    h.ok("config check");
    // What loads and does nothing is only a warning.
    let quiet = h.exec("config check");
    assert!(quiet.stderr.is_empty(), "{}", said(&quiet));
    h.write(CONFIG, "[app]\nhotkey = \"banana\"\n[[sources]]\nplugin = \"gone\"\n");
    let warned = h.exec("config check");
    assert!(warned.status.success() && warned.stdout == b"OK\n", "{}", said(&warned));
    assert!(said(&warned).contains("banana") && said(&warned).contains("gone"));
    h.write(CONFIG, "");
    let count = h.json("rule list").as_array().unwrap().len();
    h.ok("rule add kind:host boost=4");
    assert_eq!(h.json("rule list")[count]["boost"], 4);
    for _ in 0..=count {
        h.ok("rule remove 1");
    }
    assert_eq!(h.json("rule list"), json!([]));
    // Each comment stays with its row, whichever way the rows are written.
    let tables = "[[rules]] # one\nwhen = \"#a\"\nhide = true # why\n\n# two\n[[rules]]\nwhen = \"#b\"\nhide = true\n";
    let inline = "rules = [\n  { when = \"#a\", hide = true }, # why\n  # two\n  { when = \"#b\", hide = true },\n]\n";
    for text in [tables, inline] {
        h.write(CONFIG, text);
        h.ok("rule add '#c' boost=2 tags='[\"x\"]'");
        let more = h.read(CONFIG);
        assert!(more.contains("# why") && more.contains("# two"), "{more}");
        assert_eq!(h.json("rule list")[2]["tags"], json!(["x"]));
        h.ok("rule remove 1");
        let less = h.read(CONFIG);
        assert!(!less.contains("# why") && less.contains("# two"), "{less}");
        h.ok("rule remove 2");
        assert_eq!(h.json("rule list").as_array().unwrap().len(), 1);
    }
    for (args, says) in [
        ("config set look.size.x 1", "expected a table in key path"),
        ("config set look..size 1", "empty key"),
        ("config set rules 1", ""),
    ] {
        h.write(CONFIG, "[look]\nsize = 12\n");
        assert!(h.fails(args).contains(says), "{args}");
    }
    assert!(h.fails("config set look 1").contains("cannot replace a whole table"));
    // Tables in one line, too.
    h.write(CONFIG, "sources = []\nplugins = {}\nlook = { theme = \"quiet\", size = 12 } # keep\n");
    h.ok("config set look.theme console");
    h.ok("config set look.mode dark");
    h.ok("config set plugins.acorn.depth 2");
    assert_eq!(h.json("config get look.theme"), "console");
    assert_eq!(h.json("config get look.mode"), "dark");
    assert_eq!(h.json("config get plugins.acorn.depth"), 2);
    let text = h.read(CONFIG);
    assert!(text.contains("size = 12") && text.contains("# keep"), "{text}");
}

// spec: docs/specs/settings.md#12
#[test]
fn a_config_that_cannot_be_read_makes_way_for_a_new_one() {
    for old in [&b"[paths]\nindex_folders = [\"/code\"]\n"[..], b"\xff\xfe\x80"] {
        let h = Home::new();
        h.write(CONFIG, old);
        h.fails("list");
        h.fails("config check");
        h.ok("config fresh");
        assert_eq!(fs::read(h.path("config/config.old.toml")).unwrap(), old);
        assert_eq!(h.ok("config check"), "OK");
    }
}

// spec: docs/specs/command-line.md#5
#[test]
fn config_edits_of_two_programs_add_up() {
    let edit = |args: &str, kept: &str| {
        let h = Home::new();
        let before = "sources = []\n[[rules]]\nwhen = \"#old\"\nhide = true\n";
        h.write(CONFIG, before);
        // Another program is in the middle of its edit.
        let lock = fs::File::create(h.path("config/config.toml.lock")).unwrap();
        lock.lock().unwrap();
        thread::scope(|scope| {
            let edit = scope.spawn(|| h.ok(args));
            thread::sleep(Duration::from_millis(700));
            assert!(!edit.is_finished(), "{args} waits");
            h.write(CONFIG, format!("{before}[[rules]]\nwhen = \"#theirs\"\nhide = true\n"));
            lock.unlock().unwrap();
            edit.join().unwrap();
        });
        assert!(h.read(kept).contains("#theirs"), "{args}");
    };
    thread::scope(|scope| {
        for args in ["rule add '#mine' boost=1", "config set look.size 14", "rule remove 1"] {
            scope.spawn(move || edit(args, CONFIG));
        }
        scope.spawn(|| edit("config fresh", "config/config.old.toml"));
    });
}

// spec: docs/specs/command-line.md#3
#[test]
fn scaffold_scan_mark_and_run() {
    let h = Home::new();
    h.fails("plugin new ../escape");
    h.acorn();
    h.fails("plugin new acorn");
    let has_acorn = |list: Value| list.as_array().unwrap().iter().any(|one| one["id"] == "acorn");
    assert!(has_acorn(h.json("plugin list")));
    assert_eq!(h.json("list --json")[0]["id"], "acorn:acorn");
    assert!(h.ok("list --tsv").starts_with("acorn:acorn\tproject\tAcorn"));
    h.ok("tag acorn:acorn +green +green");
    h.ok("note acorn:acorn ready");
    assert_eq!(h.json("list '#green' --json")[0]["tags"], json!(["green"]));
    assert_eq!(h.json("show acorn:acorn")["note"], "ready");
    h.ok("tag acorn:acorn -green");
    // Agents work at the same time.
    thread::scope(|scope| {
        for at in 0..8 {
            let h = &h;
            scope.spawn(move || h.ok(&format!("tag acorn:acorn +t{at}")));
        }
    });
    assert_eq!(h.json("tag acorn:acorn").as_array().unwrap().len(), 8);
    h.ok("hide acorn:acorn");
    assert_eq!(h.json("list --json"), json!([]));
    h.ok("hide acorn:acorn false");
    h.ok(r#"action add print label=Print 'run=["/bin/echo","{name}"]' confirm=Print?"#);
    h.fails("run acorn:acorn print");
    assert_eq!(h.ok("run acorn:acorn print --yes"), "Acorn");
    h.fails("show missing");
    h.ok("source remove 1");
    assert_eq!(h.json("source list"), json!([]));
    // Marks that nobody can read are never written over.
    h.ok("source add acorn");
    h.write("user/marks.json", "broken");
    h.fails("tag acorn:acorn new");
    assert_eq!(h.read("user/marks.json"), "broken");
}

// spec: docs/specs/command-line.md#6
#[test]
fn the_app_answers_the_shell() {
    let h = Home::new();
    h.fails("pick");
    let here = std::env::current_dir().unwrap();
    let cancelled = || json!("cancelled");
    let cases = [
        // Words that look like options stay words.
        ("pick a b", json!({"pick":{"query":"a b"}}), json!({"picked":"/a b"}), Ok("/a b\n")),
        ("open x", json!({"open":{"id":"x"}}), json!("opened"), Ok("")),
        ("pick", json!({"pick":{"query":""}}), cancelled(), Err(130)),
        (
            "create new tide",
            json!({"make":{"text":"new tide","path":here}}),
            json!({"made":"/n"}),
            Ok("/n\n"),
        ),
        ("create", json!({"make":{"text":"","path":here}}), cancelled(), Err(130)),
        ("open y", json!({"open":{"id":"y"}}), json!({"failed":{"title":"missing"}}), Err(1)),
        ("pick --fresh", json!({"pick":{"query":"--fresh"}}), cancelled(), Err(130)),
        ("create --fresh", json!({"make":{"text":"--fresh","path":here}}), cancelled(), Err(130)),
        ("pick -- --fresh", json!({"pick":{"query":"--fresh"}}), cancelled(), Err(130)),
        ("create -- --", json!({"make":{"text":"--","path":here}}), cancelled(), Err(130)),
        ("--fresh pick a --fresh", json!({"pick":{"query":"a --fresh"}}), cancelled(), Err(130)),
    ];
    let app = h.app(cases.iter().map(|case| case.2.clone()).collect());
    for (args, _, _, end) in &cases {
        let out = h.exec(args);
        let printed = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(end.err().unwrap_or(0)), "{args}");
        assert_eq!(printed, end.unwrap_or_default(), "{args}");
    }
    let asked = cases.map(|case| case.1);
    assert_eq!(app.join().unwrap(), asked);
}

// spec: docs/specs/command-line.md#4
#[test]
fn words_that_look_like_options_stay_words() {
    let h = Home::new();
    h.acorn();
    for (args, note) in [
        ("--fresh note acorn:acorn keep --fresh", "keep --fresh"),
        ("note acorn:acorn --fresh", "--fresh"),
        ("note --fresh acorn:acorn -- --fresh", "--fresh"),
    ] {
        h.ok(args);
        assert_eq!(h.ok("note acorn:acorn"), note);
    }
    // Where it is an option, it may come anywhere before the marker.
    assert_eq!(h.json("list --fresh --json")[0]["id"], "acorn:acorn");
    assert_eq!(h.ok("list -- --json"), "acorn:acorn\tAcorn");
    assert_eq!(h.json("show acorn:acorn --fresh")["id"], "acorn:acorn");
    h.fails("list --unknown");
}

#[test]
fn fleet_never_uses_real_ssh() {
    let h = Home::new();
    h.fake("ssh");
    let fleet = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/ssh-fleet");
    // A plugin can be a link to its folder.
    fs::create_dir_all(h.path("config/plugins")).unwrap();
    fs::create_dir(h.path("fleet")).unwrap();
    for file in ["plugin.toml", "fleet.rb"] {
        fs::copy(fleet.join(file), h.path("fleet").join(file)).unwrap();
    }
    patient(&h.path("fleet/plugin.toml"));
    symlink(h.path("fleet"), h.path("config/plugins/ssh-fleet")).unwrap();
    h.write(".ssh/config", "Host * !skip -oProxyCommand=x\nHost acorn ferry\n");
    h.write("hosts", "prod acorn api");
    h.ok("source add ssh-fleet");
    h.ok("config set plugins.ssh-fleet.inventory '~/hosts'");
    let items = h.json("list kind:host --json");
    assert_eq!(items.as_array().unwrap().len(), 2, "{items}");
    let service = h.json("show ssh:acorn/api");
    assert_eq!(service["parent"], "ssh:acorn");
    assert!(!h.path("args").exists());
    let ask = json!({"protocol": 1, "ask": "preview", "item": service, "tab": "status"});
    let mut child = h.shell("exec ruby fleet/fleet.rb");
    child.current_dir(h.0.path()).stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut child = child.spawn().unwrap();
    writeln!(child.stdin.take().unwrap(), "{ask}").unwrap();
    let doc = serde_json::from_slice::<Value>(&child.wait_with_output().unwrap().stdout).unwrap();
    assert_eq!(doc["doc"]["blocks"][1]["text"], "active", "{doc}");
    assert!(h.read("args").contains("systemctl is-active -- api"));
    h.ok("run ssh:acorn ssh");
    assert_eq!(h.read("args"), "--\nacorn\n");
    h.ok("run ssh:acorn tunnel local=9000");
    assert!(h.read("args").contains("127.0.0.1:9000:localhost:80"));
    h.fails("run ssh:acorn tunnel remote=65536");
    h.ok("run ssh:acorn copy");
    assert_eq!(h.clipboard(), json!({ "public.utf8-plain-text": "acorn" }));
    h.ok("run - ssh-fleet:add host=lantern environment=dev");
    h.fails("run ssh:acorn add host=lantern environment=dev");
    h.fails("run ssh:acorn add host=-bad environment=dev");
    assert_eq!(h.json("show ssh:lantern")["facts"]["environment"], "dev");
}

// spec: docs/specs/command-line.md#7
// spec: docs/specs/plugins.md#7
#[test]
fn source_options_reach_the_program_and_a_crash_keeps_the_list() {
    let h = Home::new();
    h.acorn();
    let script = r#"require "json"
request = JSON.parse(STDIN.readline)
path = request.fetch("scan").fetch("options").fetch("path")
puts JSON.generate(put: [{id: "acorn:reef", name: "Reef", kind: "repo", path: path}])
puts JSON.generate("complete")
"#;
    h.write(MAIN, script);
    h.ok("source remove 1");
    h.ok("source add acorn 'path=/a reef'");
    assert_eq!(h.json("list --json")[0]["path"], "/a reef");
    h.write(MAIN, format!("warn 'scan failed'\nexit 4\n{script}"));
    let failed = h.exec("list --json");
    assert!(!failed.status.success() && said(&failed).contains("scan failed"));
    let rows = serde_json::from_slice::<Value>(&failed.stdout).unwrap();
    assert_eq!(rows[0]["id"], "acorn:reef");
}

#[test]
fn checking_and_listing_read_only_the_manifest() {
    let h = Home::new();
    h.acorn();
    h.write(MAIN, "File.write('ran', 'yes')");
    let manifest = "id='acorn'\nname='Acorn'\nprotocol=1\nrun=['ruby','main.rb']\n";
    h.write(MANIFEST, manifest);
    h.ok("source remove 1");
    assert_eq!(h.json("plugin check acorn")["name"], "Acorn");
    assert_eq!(h.json("plugin check \"$HOME/config/plugins/acorn\"")["name"], "Acorn");
    h.ok("plugin list");
    assert!(!h.path("config/plugins/acorn/ran").exists());
    h.write(MANIFEST, format!("{manifest}timout_ms=1000\n"));
    h.fails("plugin check acorn");
    let list = h.json("plugin list");
    let plugin = list.as_array().unwrap().iter().find(|one| one["id"] == "acorn").unwrap();
    assert!(plugin["problem"]["cause"].as_str().unwrap().contains("timout_ms"));
}

// spec: docs/specs/checkouts.md#1
#[test]
fn a_new_user_makes_a_worktree_of_a_plain_clone() {
    let h = Home::new();
    // Nothing is set up yet, only a repo is there.
    fs::remove_file(h.path(CONFIG)).unwrap();
    let git = "git -c user.name=Test -c user.email=test@example.invalid";
    let made = h.shell(&format!(
        "cd && git init -q -b main Github/acorn/reef && cd Github/acorn/reef && {git} commit -q --allow-empty -m start"
    ));
    assert!({ made }.status().unwrap().success());
    // Without a gh on this PATH, GitHub is a problem but no reason to stop.
    let json = |args: &str| serde_json::from_slice::<Value>(&h.exec(args).stdout).unwrap();
    let listed = json("list kind:repo --json");
    let id = listed[0]["id"].as_str().expect("the repo is there");
    let actions = json(&format!("actions '{id}'"));
    let worktree = |one: &&Value| one["plugin"] == "git" && one["id"] == "worktree";
    assert_eq!(actions.as_array().unwrap().iter().filter(worktree).count(), 1);
    h.ok(&format!("run '{id}' git:worktree branch=tide"));
    assert!(h.path("Github/acorn/reef.tide").is_dir());
}

/// Two actions, of which the first hands over to the second. `one` and `two`
/// are their lines in the manifest.
fn chain(one: &str, two: &str) -> Home {
    let h = Home::new();
    h.acorn();
    let mut manifest = h.read(MANIFEST);
    for (id, more) in [("one", one), ("two", two)] {
        manifest += &format!("\n[[actions]]\nid = \"{id}\"\nlabel = \"Do {id}\"\n{more}\n");
    }
    h.write(MANIFEST, manifest);
    let head = r#"require "json"
line = STDIN.readline
request = JSON.parse(line)
if request["ask"] == "run"
  if request["action"] == "one"
    File.write(File.join(ENV["HOME"], "ones"), "1", mode: "a")
    puts JSON.generate(finished: {say: "Did one", then: {action: {plugin: "acorn", id: "two", label: "Do two", values: {target: "the ferry's"}}}})
  else
    puts JSON.generate(finished: {say: JSON.generate(request["values"])})
  end
  exit
end
STDIN.reopen(IO.popen(["printf", "%s", line]))
"#;
    h.write(MAIN, format!("{head}{}", h.read(MAIN)));
    h
}

const TARGET: &str = "fields = [{ id = \"target\", label = \"Target\" }]";

// spec: docs/specs/command-line.md#3
#[test]
fn a_yes_answers_only_the_question_of_the_action_that_was_started() {
    let ask = |what: &str| format!("confirm = \"Do {what}?\"\n{TARGET}");
    let h = chain(&ask("one"), &ask("two"));
    assert!(h.fails("run acorn:acorn one").contains("Do one?"));
    let out = h.exec("run acorn:acorn one target=acorn --yes");
    let text = said(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(out.stdout.is_empty(), "two never ran");
    assert!(text.contains("Did one") && text.contains("Do two?"), "{text}");
    // The command is ready for a shell, and does not repeat the first step.
    let next = text.split_once("To confirm: ").expect("it says how to go on").1;
    let out = h.shell(next).output().unwrap();
    assert!(out.status.success(), "{next}: {}", said(&out));
    let values: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(values, json!({"target": "the ferry's"}));
    assert_eq!(h.read("ones"), "1");
}

// spec: docs/specs/actions.md#2
// spec: docs/specs/command-line.md#3
#[test]
fn what_needs_a_folder_gets_one_first() {
    let script = r#"require "json"
request = JSON.parse(STDIN.readline)
if request["ask"] == "scan"
  puts JSON.generate(put: [{id: "acorn:pull", kind: "pull", name: "Moon", on: ["branch:gone"]}])
  puts JSON.generate("complete")
else
  action = request["action"]
  File.write(File.join(ENV["HOME"], "ran"), [action, request["item"]["path"]].join(" ") + "\n", mode: "a")
  made = {say: "Made it", select: "path:/c/moon"}
  puts JSON.generate(finished: action == "make" ? made : {say: "Opened it"})
end
"#;
    for asks in [false, true] {
        let h = Home::new();
        h.acorn();
        let confirm = if asks { "confirm = \"Open it?\"\n" } else { "" };
        let make = "[[actions]]\nid = \"make\"\nlabel = \"New worktree\"\ngives = true\n";
        let edit =
            format!("[[actions]]\nid = \"edit\"\nlabel = \"Edit\"\nfolder = true\n{confirm}");
        h.write(MANIFEST, format!("{}\n{make}{edit}", h.read(MANIFEST)));
        h.write(MAIN, script);
        let out = h.exec("run acorn:pull edit --yes");
        let text = said(&out);
        if asks {
            // The yes came before there was a folder to open.
            assert!(!out.status.success() && text.contains("Open it?"), "{text}");
            assert!(text.contains("navgator run --yes path:/c/moon acorn:edit"), "{text}");
            assert_eq!(h.read("ran"), "make \n");
        } else {
            assert!(out.status.success() && text.contains("Made it"), "{text}");
            assert_eq!(String::from_utf8_lossy(&out.stdout), "Opened it\n");
            assert_eq!(h.read("ran"), "make \nedit /c/moon\n");
        }
    }
}

// spec: docs/specs/actions.md#6
#[test]
fn the_next_action_gets_only_what_was_handed_over() {
    let h = chain(TARGET, TARGET);
    let values = h.json("run acorn:acorn one target=acorn more=1");
    assert_eq!(values, json!({"target": "the ferry's"}));
    let h = chain("", "fields = [{ id = \"depth\", label = \"Depth\", required = true }]");
    let text = h.fails("run acorn:acorn one depth=1");
    for part in ["Did one", "navgator run acorn:acorn acorn:two", "depth=..."] {
        assert!(text.contains(part), "{text}");
    }
}

// spec: docs/specs/command-line.md#1
/// A pull request stands on the line of its worktree in the app. A script asks
/// for it alone, by the name of a view.
#[test]
fn a_view_lists_what_is_in_it_and_nothing_around_it() {
    let h = Home::new();
    h.acorn();
    let mut config = h.read(CONFIG);
    config.push_str("\n[[views]]\nname = \"Needs me\"\nshow = [\"kind:pull #red\"]\n");
    h.write(CONFIG, config);
    let pull = |id: &str, tag: &str| {
        json!({"id": id, "name": id, "kind": "pull", "tags": [tag],
            "parent": "acorn:oak", "on": ["acorn:oak"], "part": true})
    };
    let put = json!({"put": [{"id": "acorn:oak", "name": "Oak", "kind": "repo"},
        pull("acorn:1", "red"), pull("acorn:2", "green")]});
    h.write(MAIN, format!("puts <<'END'\n{put}\n\"complete\"\nEND\n"));
    let ids = |args: &str| {
        let rows = h.json(args);
        let ids = rows.as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned());
        ids.collect::<Vec<_>>()
    };
    assert_eq!(ids("list view:needs-me --json"), ["acorn:1"]);
    assert_eq!(ids("list kind:pull --json").len(), 2);
    assert!(ids("list view:nobody-knows --json").is_empty());
}

// spec: docs/specs/command-line.md#2
#[test]
fn text_never_shows_the_id_of_something_else() {
    let h = Home::new();
    h.acorn();
    let script = |item: Value| {
        let put = json!({"put": [{"id": "acorn:a b", "name": "Plain", "kind": "repo"}, item]});
        h.write(MAIN, format!("puts <<'END'\n{put}\n\"complete\"\nEND\n"));
    };
    for id in ["acorn:a\tb", "acorn:a\nb", "acorn:a\rb"] {
        script(json!({"id": id, "name": "Odd", "kind": "repo"}));
        for args in ["list", "list --tsv"] {
            let out = h.exec(args);
            assert!(out.stdout.is_empty(), "{id:?}");
            assert!(said(&out).contains("--json"), "{}", said(&out));
        }
        let rows = h.json("list --json");
        assert!(rows.as_array().unwrap().iter().any(|row| row["id"] == id));
    }
    // A path is something to act on, too, and a name is not.
    script(json!({"id": "acorn:c", "name": "Odd", "kind": "repo", "path": "/a\tb"}));
    h.fails("list --tsv");
    h.ok("list");
    script(json!({"id": "acorn:c", "name": "Odd\tone", "kind": "repo"}));
    assert!(h.ok("list --tsv").contains("acorn:c\trepo\tOdd one"));
}

// spec: docs/specs/command-line.md#6
/// The app can end while it reads the question. That is no reader that left.
#[test]
fn an_app_that_ends_in_the_middle_is_named() {
    let home = Home::new();
    fs::create_dir_all(home.path("cache")).unwrap();
    let server = UnixListener::bind(home.path("cache/app.sock")).unwrap();
    thread::spawn(move || drop(server.accept().unwrap()));
    // More than fits into a socket.
    let out = home.exec("pick $(head -c 200000 /dev/zero | tr '\\0' a)");
    assert!(!out.status.success() && !said(&out).trim().is_empty(), "{}", said(&out));
}

// spec: docs/specs/command-line.md#8
#[test]
fn a_reader_that_left_is_no_crash() {
    let h = Home::new();
    for args in ["config schema 2>said", "config schema 2>&1", "--help 2>said", "show missing 2>&1"]
    {
        // The pipe is one of this shell, so no program of another test has it.
        let script = format!(
            "cd; rm -f gone said; {{ until test -e gone; do sleep 0.01; done; navgator {args}; echo $? >code; }} \
             | {{ exec <&-; : >gone; }}"
        );
        assert!(h.shell(&script).status().unwrap().success());
        assert_eq!(h.read("code"), "1\n", "{args}");
        assert_eq!(fs::read_to_string(h.path("said")).unwrap_or_default(), "", "{args}");
    }
}

/// A picture with big square letters, as a BMP file without a library.
fn picture(text: &str) -> Vec<u8> {
    const LETTERS: &[(char, [u8; 7])] = &[
        ('T', [31, 4, 4, 4, 4, 4, 4]),
        ('I', [14, 4, 4, 4, 4, 4, 14]),
        ('D', [30, 17, 17, 17, 17, 17, 30]),
        ('E', [31, 16, 16, 30, 16, 16, 31]),
        ('L', [16, 16, 16, 16, 16, 16, 31]),
        ('N', [17, 25, 21, 19, 17, 17, 17]),
    ];
    const DOT: usize = 8;
    let (wide, high) = ((text.len() * 6 + 8) * DOT, 24 * DOT);
    let mut dots = vec![255_u8; wide * high * 4];
    for (at, letter) in text.chars().enumerate() {
        let (_, rows) = LETTERS.iter().find(|(one, _)| *one == letter).unwrap();
        for y in 0..7 * DOT {
            for x in (0..5 * DOT).filter(|x| rows[y / DOT] >> (4 - x / DOT) & 1 == 1) {
                // The first line of the file is the lowest one.
                let line = high - 1 - (y + 8 * DOT);
                let dot = (line * wide + (at * 6 + 4) * DOT + x) * 4;
                dots[dot..dot + 3].fill(0);
            }
        }
    }
    let number = |number: usize| u32::try_from(number).unwrap().to_le_bytes();
    let mut file = b"BM".to_vec();
    file.extend([number(54 + dots.len()), number(0), number(54), number(40)].concat());
    file.extend([number(wide), number(high), 0x20_0001_u32.to_le_bytes()].concat());
    file.extend([number(0), number(dots.len()), [0; 4], [0; 4], [0; 4], [0; 4]].concat());
    file.extend(dots);
    file
}

// spec: docs/specs/picture-text.md#8
#[test]
fn a_program_of_its_own_reads_a_picture() {
    let home = Home::new();
    let read = |content: &[u8]| {
        let path = home.path("a.bmp");
        fs::write(&path, content).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_navgator"))
            .arg("--text-in-picture")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(path.to_str().unwrap().as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    };
    let out = read(&picture("TIDELINE"));
    let text = String::from_utf8_lossy(&out.stdout).to_uppercase();
    assert!(out.status.success() && text.contains("TIDE"), "{text:?} {}", said(&out));
    let out = read(b"no picture");
    assert!(!out.status.success() && out.stdout.is_empty() && !said(&out).is_empty());
}

// spec: docs/specs/command-line.md#11
#[test]
fn a_name_of_a_stranger_cannot_control_the_terminal() {
    let home = Home::new();
    home.acorn();
    let name = r"\u001b]0;owned\u0007re\u009b2Jef";
    let item = format!(r#"{{"id":"acorn:acorn","kind":"x","name":"{name}"}}"#);
    let script = format!("echo '{{\"put\":[{item}]}}'\necho '\"complete\"'\n");
    home.write("config/plugins/acorn/say.sh", script);
    let manifest = home.read("config/plugins/acorn/plugin.toml");
    let run = manifest.lines().find(|line| line.starts_with("run")).unwrap();
    let ours = manifest.replace(run, "run = [\"sh\", \"say.sh\"]");
    home.write("config/plugins/acorn/plugin.toml", &ours);
    let controls = |text: &str| text.contains(|sign: char| sign.is_control() && sign != '\t');
    let list = home.ok("list");
    assert!(list.contains("ef") && !controls(&list), "{list:?}");
    assert!(!controls(&home.ok("list --tsv")));
    // What a folder and the config say of themselves is JSON too.
    let named = ours.replace("name = \"acorn\"", &format!("name = \"{}\"", "re\u{9b}2Jef"));
    assert_ne!(named, ours);
    home.write("config/plugins/acorn/plugin.toml", &named);
    home.ok("rule add acorn 'tags=[\"re\u{9b}2Jef\"]'");
    for args in ["plugin check acorn", "plugin list", "config get", "rule list"] {
        let said = home.ok(args);
        assert!(said.contains(r"\u009b") && !controls(&said), "{args}: {said:?}");
    }
    // For a program each letter counts, and JSON can say it without the sign.
    let all = home.ok("list --json");
    assert!(!controls(&all), "{all:?}");
    let exact = serde_json::from_str::<String>(&format!("\"{name}\"")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&all).unwrap()[0]["name"], exact.as_str());
    // A message on the error output, from a source that fails.
    let bad = format!(r#"{{"failed":{{"title":"{name}"}}}}"#);
    home.write("config/plugins/acorn/say.sh", format!("echo '{bad}'\n"));
    let said = home.fails("list --fresh");
    assert!(said.contains("ef") && !controls(&said.replace('\n', "")), "{said:?}");
}

// spec: docs/specs/clipboard.md#14
#[test]
fn a_new_password_is_copied_with_the_mark_of_a_secret() {
    let home = Home::new();
    home.write(CONFIG, "[[sources]]\nplugin = \"generator\"\n");
    let out = home.exec("run generator:hex copy");
    assert!(out.status.success(), "{}", said(&out));
    let all = home.clipboard();
    let secret = all["public.utf8-plain-text"].as_str().unwrap();
    assert_eq!(secret.len(), 64);
    assert_eq!(all["org.nspasteboard.ConcealedType"], "", "a history would keep it");
    assert!(!said(&out).contains(secret) && out.stdout.is_empty());
}

// spec: docs/specs/clipboard.md#3,15
#[test]
fn the_command_marks_a_copy_as_secret() {
    let home = Home::new();
    home.write(CONFIG, "[[sources]]\nplugin = \"clipboard\"\n");
    for (text, marks) in [("tide", true), ("a newer copy", false)] {
        let clip = json!({ "clips": [{ "id": "a", "at": 1, "body": { "text": "tide" } }] });
        home.write("user/clipboard/clips.json", clip.to_string());
        home.write("clipboard", json!({ "public.utf8-plain-text": text }).to_string());
        home.ok("list");
        home.ok("run clip:a clipboard:secret");
        assert!(!home.read("user/clipboard/clips.json").contains("tide"));
        let all = home.clipboard();
        assert_eq!(all["public.utf8-plain-text"], text, "the user can still paste it");
        assert_eq!(all["org.nspasteboard.ConcealedType"] == "", marks);
    }
}

// spec: docs/specs/picture-text.md#3,7
#[test]
fn the_command_copies_the_text_of_a_picture_and_never_lists_it() {
    let home = Home::new();
    home.write(
        CONFIG,
        "[[sources]]\nplugin = \"screenshots\"\n[plugins.screenshots]\ntext = false\n",
    );
    home.write("Desktop/tide.bmp", picture("TIDELINE"));
    let mark = "xattr -w com.apple.metadata:kMDItemScreenCaptureType x \"$HOME/Desktop/tide.bmp\"";
    assert!(home.shell(mark).status().unwrap().success());
    let id = format!("path:{}", home.path("Desktop/tide.bmp").display());
    home.ok(&format!("run '{id}' copy-text"));
    assert!(home.read("clipboard").to_uppercase().contains("TIDE"), "{}", home.read("clipboard"));
    assert!(!home.path("user/screenshots").exists(), "it kept nothing");

    // Kept by the app, and still not for others.
    home.write(CONFIG, "[[sources]]\nplugin = \"screenshots\"\n");
    home.ok("list");
    let all = ["list --json", "list --tsv", &format!("show '{id}'")].map(|args| home.ok(args));
    assert!(all.iter().all(|text| text.contains("tide.bmp")));
    assert!(all.iter().all(|text| !text.contains("inside")), "{all:?}");
}
