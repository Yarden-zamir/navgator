use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::{
        fs::{symlink, PermissionsExt},
        net::UnixListener,
    },
    path::Path,
    process::{Command, Output},
    thread,
};
use tempfile::{tempdir_in, TempDir};

struct Home(TempDir);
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
        let short = |folder: &std::path::PathBuf| folder.as_os_str().len() < 48;
        let folder = Some(std::env::temp_dir()).filter(short);
        let home = Self(tempdir_in(folder.unwrap_or("/tmp".into())).unwrap());
        fs::create_dir(home.path().join("config")).unwrap();
        fs::write(
            home.path().join("config/config.toml"),
            "sources = []\nrules = []\n[look]\nsize = 12 # keep\n",
        )
        .unwrap();
        home
    }
    fn path(&self) -> &Path {
        self.0.path()
    }
    fn exec(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_navgator"))
            .env("NAVGATOR_HOME", self.path())
            .env("HOME", self.path())
            .env("PATH", format!("{}:/usr/bin:/bin", self.path().display()))
            .args(args)
            .output()
            .unwrap()
    }
    fn ok(&self, args: &[&str]) -> String {
        let out = self.exec(args);
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim_end().to_owned()
    }
    /// Make a new plugin. How fast it answers says how busy this Mac is, and
    /// nothing about the command, so it gets all the time that it needs.
    fn plugin(&self, id: &str) -> String {
        let dir = self.ok(&["plugin", "new", id]);
        patient(&Path::new(&dir).join("plugin.toml"));
        dir
    }
    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }
    fn fails(&self, args: &[&str]) {
        let out = self.exec(args);
        assert!(!out.status.success() && !out.stderr.is_empty(), "{args:?}");
    }
    fn fake(&self, program: &str) {
        let path = self.path().join(program);
        fs::write(&path,"#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$HOME/args\"\n/bin/cat > \"$HOME/input\"\necho active\n").unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap()
    }
}

#[test]
fn config_edits_preserve_comments_and_defaults() {
    let h = Home::new();
    let path = h.ok(&["config", "path"]);
    h.ok(&["config", "set", "look.size", "14"]);
    let before = fs::read_to_string(&path).unwrap();
    assert!(before.contains("14 # keep"), "{before}");
    h.fails(&["config", "set", "look.density", "unknown"]);
    h.fails(&["source", "remove", "0"]);
    assert_eq!(before, fs::read_to_string(&path).unwrap());
    assert_eq!(h.json(&["config", "get", "look.size"]), 14.0);
    assert!(h.json(&["config", "schema"]).is_object());
    h.ok(&["config", "check"]);
    fs::write(&path, "").unwrap();
    let count = h.json(&["rule", "list"]).as_array().unwrap().len();
    h.ok(&["rule", "add", "kind:host", "boost=4"]);
    assert_eq!(h.json(&["rule", "list"])[count]["boost"], 4);
    for _ in 0..=count {
        h.ok(&["rule", "remove", "1"]);
    }
    assert_eq!(h.json(&["rule", "list"]), json!([]));
}

#[test]
fn scaffold_scan_mark_and_run() {
    let h = Home::new();
    h.fails(&["plugin", "new", "../escape"]);
    let dir = h.plugin("acorn");
    h.fails(&["plugin", "new", "acorn"]);
    assert_eq!(h.json(&["plugin", "check", &dir])["id"], "acorn");
    assert!(h
        .json(&["plugin", "list"])
        .as_array()
        .unwrap()
        .iter()
        .any(|i| i["id"] == "acorn"));
    h.ok(&["source", "add", "acorn"]);
    let id = "acorn:acorn";
    assert_eq!(h.json(&["list", "--json"])[0]["id"], id);
    assert!(h
        .ok(&["list", "--tsv"])
        .starts_with("acorn:acorn\tproject\tAcorn"));
    h.ok(&["tag", id, "+green", "+green"]);
    h.ok(&["note", id, "keep", "--fresh", "words"]);
    assert_eq!(h.ok(&["note", id]), "keep --fresh words");
    h.ok(&["note", id, "ready"]);
    assert_eq!(
        h.json(&["list", "#green", "--json"])[0]["tags"],
        json!(["green"])
    );
    assert_eq!(h.json(&["show", id])["note"], "ready");
    h.ok(&["tag", id, "-green"]);
    // Agents work at the same time.
    let tags = (0..8).map(|at| format!("+t{at}")).collect::<Vec<_>>();
    thread::scope(|scope| {
        for tag in &tags {
            scope.spawn(|| h.ok(&["tag", id, tag]));
        }
    });
    assert_eq!(h.json(&["tag", id]).as_array().unwrap().len(), tags.len());
    h.ok(&["hide", id]);
    assert_eq!(h.json(&["list", "--json"]), json!([]));
    h.ok(&["hide", id, "false"]);
    h.ok(&[
        "action",
        "add",
        "print",
        "label=Print",
        r#"run=["/bin/echo","{name}"]"#,
        "confirm=Print?",
    ]);
    h.fails(&["run", id, "print"]);
    assert_eq!(h.ok(&["run", id, "print", "--yes"]), "Acorn");
    h.fails(&["show", "missing"]);
    h.ok(&["source", "remove", "1"]);
    assert_eq!(h.json(&["source", "list"]), json!([]));
}

#[test]
fn app_protocol() {
    let h = Home::new();
    let dir = h.path().join("cache");
    fs::create_dir(&dir).unwrap();
    h.fails(&["pick"]);
    let server = UnixListener::bind(dir.join("app.sock")).unwrap();
    let here = std::env::current_dir().unwrap();
    let job = thread::spawn(move || {
        for (expected, reply) in [
            (json!({"pick":{"query":"a b"}}), json!({"picked":"/a b"})),
            (json!({"open":{"id":"x"}}), json!("opened")),
            (json!({"pick":{"query":""}}), json!("cancelled")),
            (
                json!({"make":{"text":"new tide","path":here}}),
                json!({"made":"/new tide"}),
            ),
            (json!({"make":{"text":"","path":here}}), json!("cancelled")),
            (
                json!({"open":{"id":"y"}}),
                json!({"failed":{"title":"missing"}}),
            ),
        ] {
            let (mut socket, _) = server.accept().unwrap();
            let mut line = String::new();
            BufReader::new(&socket).read_line(&mut line).unwrap();
            assert_eq!(serde_json::from_str::<Value>(&line).unwrap(), expected);
            writeln!(socket, "{reply}").unwrap();
        }
    });
    assert_eq!(h.ok(&["pick", "a", "b"]), "/a b");
    h.ok(&["open", "x"]);
    assert_eq!(h.exec(&["pick"]).status.code(), Some(130));
    assert_eq!(h.ok(&["create", "new", "tide"]), "/new tide");
    let cancelled = h.exec(&["create"]);
    assert_eq!(cancelled.status.code(), Some(130));
    assert!(cancelled.stdout.is_empty());
    h.fails(&["open", "y"]);
    job.join().unwrap();
}

#[test]
fn fleet_never_uses_real_ssh() {
    let h = Home::new();
    h.fake("ssh");
    symlink("/usr/bin/uname", h.path().join("uname")).unwrap();
    h.fake("pbcopy");
    let fleet = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/ssh-fleet");
    let plugins = h.path().join("config/plugins");
    fs::create_dir(&plugins).unwrap();
    let copy = h.path().join("fleet");
    fs::create_dir(&copy).unwrap();
    for file in ["plugin.toml", "fleet.rb"] {
        fs::copy(fleet.join(file), copy.join(file)).unwrap();
    }
    patient(&copy.join("plugin.toml"));
    symlink(&copy, plugins.join("ssh-fleet")).unwrap();
    fs::create_dir(h.path().join(".ssh")).unwrap();
    fs::write(
        h.path().join(".ssh/config"),
        "Host * !skip -oProxyCommand=x\nHost acorn ferry\n",
    )
    .unwrap();
    fs::write(h.path().join("hosts"), "prod acorn api").unwrap();
    h.ok(&["source", "add", "ssh-fleet"]);
    h.ok(&["config", "set", "plugins.ssh-fleet.inventory", "~/hosts"]);
    let items = h.json(&["list", "kind:host", "--json"]);
    assert_eq!(items.as_array().unwrap().len(), 2, "{items}");
    let id = "ssh:acorn";
    let service = h.json(&["show", "ssh:acorn/api"]);
    assert_eq!(service["parent"], id);
    assert!(!h.path().join("args").exists());
    let mut child = Command::new("/usr/bin/ruby")
        .arg(fleet.join("fleet.rb"))
        .env("HOME", h.path())
        .env("PATH", h.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({"protocol":1,"ask":"preview","item":service,"tab":"status"})
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    let doc: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(doc["doc"]["blocks"][1]["text"], "active", "{doc}");
    let args = || fs::read_to_string(h.path().join("args")).unwrap();
    assert!(args().contains("systemctl is-active -- api"));
    h.ok(&["run", id, "ssh"]);
    assert_eq!(args(), "--\nacorn\n");
    h.ok(&["run", id, "tunnel", "local=9000"]);
    assert!(args().contains("127.0.0.1:9000:localhost:80"));
    h.fails(&["run", id, "tunnel", "remote=65536"]);
    h.ok(&["run", id, "copy"]);
    assert_eq!(fs::read_to_string(h.path().join("input")).unwrap(), "acorn");
    h.ok(&[
        "run",
        "-",
        "ssh-fleet:add",
        "host=lantern",
        "environment=dev",
    ]);
    h.fails(&["run", id, "add", "host=lantern", "environment=dev"]);
    h.fails(&["run", id, "add", "host=-bad", "environment=dev"]);
    assert_eq!(
        h.json(&["show", "ssh:lantern"])["facts"]["environment"],
        "dev"
    );
}

#[test]
fn source_options_reach_a_real_repo_and_a_crash_retains_it() {
    let h = Home::new();
    let repo = h.path().join("acorn repo");
    assert!(Command::new("git")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["init", "-q"])
        .arg(&repo)
        .status()
        .unwrap()
        .success());
    let dir = h.plugin("fixture");
    let script = Path::new(&dir).join("main.rb");
    fs::write(
        &script,
        r#"require "json"
request = JSON.parse(STDIN.readline)
if request["ask"] == "scan"
  path = request.fetch("scan").fetch("options").fetch("path")
  raise "No repository" unless File.exist?(File.join(path, ".git", "HEAD"))
  puts JSON.generate(put: [{id: "fixture:acorn", name: "Acorn", kind: "repo", path: path}])
  puts JSON.generate("complete")
end
"#,
    )
    .unwrap();
    h.ok(&[
        "source",
        "add",
        "fixture",
        &format!("path={}", repo.display()),
    ]);
    assert_eq!(
        h.json(&["list", "--json"])[0]["path"],
        repo.to_str().unwrap()
    );
    let text = fs::read_to_string(&script).unwrap();
    fs::write(
        &script,
        text.replace(
            "  path = request",
            "  warn 'scan failed'\n  exit 4\n  path = request",
        ),
    )
    .unwrap();
    let failed = h.exec(&["list", "--json"]);
    assert!(!failed.status.success());
    assert!(String::from_utf8_lossy(&failed.stderr).contains("scan failed"));
    assert_eq!(
        serde_json::from_slice::<Value>(&failed.stdout).unwrap()[0]["id"],
        "fixture:acorn"
    );
    fs::create_dir_all(h.path().join("user")).unwrap();
    let marks = h.path().join("user/marks.json");
    fs::write(&marks, "broken").unwrap();
    h.fails(&["tag", "fixture:acorn", "new"]);
    assert_eq!(fs::read_to_string(marks).unwrap(), "broken");
}

#[test]
fn checking_and_listing_read_only_the_manifest() {
    let home = Home::new();
    let dir = home.plugin("acorn");
    let dir = Path::new(&dir);
    fs::write(dir.join("main.rb"), "File.write('ran', 'yes')").unwrap();
    let manifest = dir.join("plugin.toml");
    fs::write(
        &manifest,
        "id='acorn'\nname='Acorn'\nprotocol=1\nrun=['ruby','main.rb']\n",
    )
    .unwrap();
    assert_eq!(home.json(&["plugin", "check", "acorn"])["name"], "Acorn");
    home.ok(&["plugin", "list"]);
    assert!(!dir.join("ran").exists());
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str("timout_ms=1000\n");
    fs::write(&manifest, text).unwrap();
    home.fails(&["plugin", "check", "acorn"]);
    let list = home.json(&["plugin", "list"]);
    let plugin = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "acorn")
        .unwrap();
    assert!(plugin["problem"]["cause"]
        .as_str()
        .unwrap()
        .contains("timout_ms"));
}

#[test]
fn an_old_config_makes_way_for_a_new_one() {
    let h = Home::new();
    let file = |name: &str| h.path().join("config").join(name);
    let old = "[paths]\nindex_folders = [\"/code\"]\n";
    fs::write(file("config.toml"), old).unwrap();
    h.fails(&["list"]);
    h.ok(&["config", "fresh"]);
    assert_eq!(fs::read_to_string(file("config.old.toml")).unwrap(), old);
    assert_eq!(h.ok(&["config", "check"]), "OK");
}

#[test]
fn a_new_user_makes_a_worktree_of_a_plain_clone() {
    let h = Home::new();
    // Nothing is set up yet, only a repo is there.
    fs::remove_file(h.path().join("config/config.toml")).unwrap();
    let repo = h.path().join("Github/acorn/reef");
    let git = |args: &[&str]| {
        let done = Command::new("git")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
            ])
            .args(args)
            .status();
        assert!(done.unwrap().success(), "{args:?}");
    };
    let path = repo.to_str().unwrap();
    git(&["init", "-q", "-b", "main", path]);
    git(&["-C", path, "commit", "-q", "--allow-empty", "-m", "start"]);
    // Without a gh on this PATH, GitHub is a problem but no reason to stop.
    let listed = h.exec(&["list", "kind:repo", "--json"]);
    let listed = serde_json::from_slice::<Value>(&listed.stdout).unwrap();
    let id = listed[0]["id"].as_str().expect("the repo is there");

    let actions = h.exec(&["actions", id]);
    let actions = serde_json::from_slice::<Value>(&actions.stdout).unwrap();
    let worktree = |one: &&Value| one["plugin"] == "git" && one["id"] == "worktree";
    assert_eq!(
        actions.as_array().unwrap().iter().filter(worktree).count(),
        1
    );
    let made = h.exec(&["run", id, "git:worktree", "branch=tide"]);
    let said = String::from_utf8_lossy(&made.stderr);
    assert!(made.status.success(), "{said}");
    assert!(h.path().join("Github/acorn/reef.tide").is_dir());
}

/// Two actions, of which the first hands over to the second. `one` and `two`
/// are their lines in the manifest.
fn chain(h: &Home, one: &str, two: &str) {
    let dir = h.plugin("acorn");
    let file = |name: &str| Path::new(&dir).join(name);
    let mut manifest = fs::read_to_string(file("plugin.toml")).unwrap();
    for (id, more) in [("one", one), ("two", two)] {
        manifest += &format!("\n[[actions]]\nid = \"{id}\"\nlabel = \"Do {id}\"\n{more}\n");
    }
    fs::write(file("plugin.toml"), manifest).unwrap();
    let script = fs::read_to_string(file("main.rb")).unwrap();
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
    fs::write(file("main.rb"), format!("{head}{script}")).unwrap();
    h.ok(&["source", "add", "acorn"]);
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

const TARGET: &str = "fields = [{ id = \"target\", label = \"Target\" }]";

#[test]
fn a_yes_answers_only_the_question_of_the_action_that_was_started() {
    let h = Home::new();
    let one = format!("confirm = \"Do one?\"\n{TARGET}");
    let two = format!("confirm = \"Do two?\"\n{TARGET}");
    chain(&h, &one, &two);
    let out = h.exec(&["run", "acorn:acorn", "one"]);
    assert!(said(&out).contains("Do one?"), "{}", said(&out));
    let out = h.exec(&["run", "acorn:acorn", "one", "target=acorn", "--yes"]);
    let text = said(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(out.stdout.is_empty(), "two never ran");
    assert!(
        text.contains("Did one") && text.contains("Do two?"),
        "{text}"
    );
    // The command is ready for a shell, and does not repeat the first step.
    let next = text.lines().find_map(|line| {
        let at = line.find("navgator run ")?;
        Some(line[at..].to_owned())
    });
    let next = next.expect("it says how to go on");
    let bin = Path::new(env!("CARGO_BIN_EXE_navgator")).parent().unwrap();
    let out = Command::new("/bin/sh")
        .args(["-c", &next])
        .env("NAVGATOR_HOME", h.path())
        .env("HOME", h.path())
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()
        .unwrap();
    assert!(out.status.success(), "{next}: {}", said(&out));
    let values: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(values, json!({"target": "the ferry's"}));
    assert_eq!(fs::read_to_string(h.path().join("ones")).unwrap(), "1");
}

#[test]
fn the_next_action_gets_only_what_was_handed_over() {
    let h = Home::new();
    chain(&h, TARGET, TARGET);
    let values = h.json(&["run", "acorn:acorn", "one", "target=acorn", "more=1"]);
    assert_eq!(values, json!({"target": "the ferry's"}));
}

#[test]
fn a_next_action_that_needs_more_says_how_to_go_on() {
    let h = Home::new();
    let two = "fields = [{ id = \"depth\", label = \"Depth\", required = true }]";
    chain(&h, "", two);
    let out = h.exec(&["run", "acorn:acorn", "one", "depth=1"]);
    let text = said(&out);
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("Did one"), "{text}");
    assert!(
        text.contains("navgator run acorn:acorn acorn:two"),
        "{text}"
    );
    assert!(text.contains("depth=..."), "{text}");
}

#[test]
fn config_edits_of_two_programs_add_up() {
    let h = Home::new();
    let path = h.ok(&["config", "path"]);
    for args in [
        &["rule", "add", "#mine", "boost=1"][..],
        &["config", "set", "look.size", "14"],
        &["rule", "remove", "1"],
        &["config", "fresh"],
    ] {
        let before = "sources = []\n[[rules]]\nwhen = \"#old\"\nhide = true\n";
        fs::write(&path, before).unwrap();
        // Another program is in the middle of its edit.
        let lock = fs::File::create(format!("{path}.lock")).unwrap();
        lock.lock().unwrap();
        thread::scope(|scope| {
            let edit = scope.spawn(|| h.ok(args));
            thread::sleep(std::time::Duration::from_millis(700));
            assert!(!edit.is_finished(), "{args:?} waits");
            let theirs = "[[rules]]\nwhen = \"#theirs\"\nhide = true\n";
            fs::write(&path, format!("{before}{theirs}")).unwrap();
            lock.unlock().unwrap();
            edit.join().unwrap();
        });
        let kept = if args[1] == "fresh" {
            path.replace("config.toml", "config.old.toml")
        } else {
            path.clone()
        };
        let text = fs::read_to_string(kept).unwrap();
        assert!(text.contains("#theirs"), "{args:?}: {text}");
    }
}

#[test]
fn text_never_shows_the_id_of_something_else() {
    let h = Home::new();
    let dir = h.plugin("acorn");
    h.ok(&["source", "add", "acorn"]);
    let script = |item: Value| {
        let put = json!({"put": [{"id": "acorn:a b", "name": "Plain", "kind": "repo"}, item]});
        let text = format!("puts <<'END'\n{put}\n\"complete\"\nEND\n");
        fs::write(Path::new(&dir).join("main.rb"), text).unwrap();
    };
    for id in ["acorn:a\tb", "acorn:a\nb", "acorn:a\rb"] {
        script(json!({"id": id, "name": "Odd", "kind": "repo"}));
        for args in [&["list"][..], &["list", "--tsv"]] {
            let out = h.exec(args);
            assert_eq!(out.status.code(), Some(1), "{id:?}");
            assert!(out.stdout.is_empty(), "{id:?}");
            assert!(said(&out).contains("--json"), "{}", said(&out));
        }
        let rows = h.json(&["list", "--json"]);
        assert!(rows.as_array().unwrap().iter().any(|row| row["id"] == id));
    }
    // A path is something to act on, too, and a name is not.
    script(json!({"id": "acorn:c", "name": "Odd", "kind": "repo", "path": "/a\tb"}));
    h.fails(&["list", "--tsv"]);
    h.ok(&["list"]);
    script(json!({"id": "acorn:c", "name": "Odd\tone", "kind": "repo"}));
    assert!(h.ok(&["list", "--tsv"]).contains("acorn:c\trepo\tOdd one"));
}

#[test]
fn words_that_look_like_options_stay_words() {
    let h = Home::new();
    let dir = h.path().join("cache");
    fs::create_dir(&dir).unwrap();
    let server = UnixListener::bind(dir.join("app.sock")).unwrap();
    let job = thread::spawn(move || {
        let asked = |(socket, _): (std::os::unix::net::UnixStream, _)| {
            let mut line = String::new();
            BufReader::new(&socket).read_line(&mut line).unwrap();
            writeln!(&socket, "{}", json!("cancelled")).unwrap();
            let ask = serde_json::from_str::<Value>(&line).unwrap();
            let text = ask.pointer("/pick/query").or(ask.pointer("/make/text"));
            text.unwrap().as_str().unwrap().to_owned()
        };
        (0..5)
            .map(|_| asked(server.accept().unwrap()))
            .collect::<Vec<_>>()
    });
    for args in [
        &["pick", "--fresh"][..],
        &["create", "--fresh"],
        &["pick", "--", "--fresh"],
        &["create", "--", "--"],
        &["--fresh", "pick", "a", "--fresh"],
    ] {
        assert_eq!(h.exec(args).status.code(), Some(130), "{args:?}");
    }
    assert_eq!(
        job.join().unwrap(),
        ["--fresh", "--fresh", "--fresh", "--", "a --fresh"]
    );
    h.plugin("acorn");
    h.ok(&["source", "add", "acorn"]);
    let id = "acorn:acorn";
    let note = |args: &[&str]| {
        h.ok(args);
        h.ok(&["note", id])
    };
    assert_eq!(
        note(&["--fresh", "note", id, "keep", "--fresh"]),
        "keep --fresh"
    );
    assert_eq!(note(&["note", id, "--fresh"]), "--fresh");
    assert_eq!(note(&["note", "--fresh", id, "--", "--fresh"]), "--fresh");
    // Where it is an option, it may come anywhere before the marker.
    assert_eq!(h.json(&["list", "--fresh", "--json"])[0]["id"], id);
    assert_eq!(h.ok(&["list", "--", "--json"]), "acorn:acorn\tAcorn");
    assert_eq!(h.json(&["show", id, "--fresh"])["id"], id);
    h.fails(&["list", "--unknown"]);
}

#[test]
fn a_reader_that_left_is_no_crash() {
    let h = Home::new();
    for (args, both) in [
        (&["config", "schema"][..], false),
        (&["config", "schema"], true),
        (&["--help"], false),
        (&["show", "missing"], true),
    ] {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let mut command = Command::new(env!("CARGO_BIN_EXE_navgator"));
        command.env("NAVGATOR_HOME", h.path()).env("HOME", h.path());
        if both {
            command.stderr(writer.try_clone().unwrap());
        }
        let out = command.stdout(writer).args(args).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert_eq!(said(&out), "", "{args:?}");
    }
}

#[test]
fn config_set_changes_an_inline_table() {
    let h = Home::new();
    let path = h.ok(&["config", "path"]);
    let text = "sources = []\nlook = { theme = \"quiet\", size = 12 } # keep\n";
    fs::write(&path, text).unwrap();
    h.ok(&["config", "set", "look.theme", "console"]);
    h.ok(&["config", "set", "look.mode", "dark"]);
    assert_eq!(h.json(&["config", "get", "look.theme"]), "console");
    assert_eq!(h.json(&["config", "get", "look.mode"]), "dark");
    let text = fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("size = 12") && text.contains("# keep"),
        "{text}"
    );
    fs::write(&path, "sources = []\nplugins = {}\n").unwrap();
    h.ok(&["config", "set", "plugins.acorn.depth", "2"]);
    assert_eq!(h.json(&["config", "get", "plugins.acorn.depth"]), 2);
}

#[test]
fn a_new_config_replaces_one_that_is_no_text() {
    let h = Home::new();
    let path = h.ok(&["config", "path"]);
    fs::write(&path, b"\xff\xfe\x80").unwrap();
    h.fails(&["config", "check"]);
    h.ok(&["config", "fresh"]);
    h.ok(&["config", "check"]);
    let old = Path::new(&path).with_file_name("config.old.toml");
    assert_eq!(fs::read(old).unwrap(), b"\xff\xfe\x80");
}
