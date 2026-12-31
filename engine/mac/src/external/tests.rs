use super::*;
use navgator_core::{
    item::ItemId,
    memory::{hear, Heard},
};
use serde_json::json;
use std::{
    fs, thread,
    time::{Duration, Instant},
};
use tempfile::{tempdir, TempDir};

/// A plugin whose program is a line of shell. It gets a minute, because on a
/// busy Mac a shell alone can need seconds to start.
struct Acorn(TempDir);

impl Acorn {
    fn new(body: &str) -> Self {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("test.sh"), format!("read -r request\n{body}\n")).unwrap();
        let acorn = Self(dir);
        acorn.manifest(
            r#"
run = ["sh", "test.sh"]
timeout_ms = 60000
[source]
type = "object"
[[previews]]
id = "a"
title = "Status"
load = "on-open"
"#,
        );
        acorn
    }

    fn manifest(&self, rest: &str) {
        let text = format!("id = \"acorn\"\nname = \"Acorn\"\nprotocol = 1\n{rest}");
        fs::write(self.path("plugin.toml"), text).unwrap();
    }

    fn change(&self, from: &str, to: &str) {
        let text = fs::read_to_string(self.path("plugin.toml")).unwrap();
        fs::write(self.path("plugin.toml"), text.replace(from, to)).unwrap();
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn load(&self) -> External {
        External::load(self.0.path()).unwrap()
    }

    fn scan(&self) -> Heard<Batch> {
        self.scan_until(&Cancel::default())
    }

    fn scan_until(&self, cancel: &Cancel) -> Heard<Batch> {
        hear(cancel, |sink| self.load().scan(&Scan::default(), sink))
    }
}

fn item(id: &str, kind: &str) -> Item {
    Item::new(ItemId::new(id), kind, "Acorn")
}

/// Wait for the event itself, however busy the Mac is.
fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(60), "no {what}");
        thread::sleep(Duration::from_millis(3));
    }
}

// spec: docs/specs/plugins.md#7
#[test]
fn a_scan_that_fails_brings_nothing_and_says_why() {
    for end in ["echo invalid", "exit 9", r#"echo '{"failed":{"title":"offline"}}'"#] {
        let heard =
            Acorn::new(&format!("echo '\"complete\"'; echo first >&2; echo last >&2; {end}"))
                .scan();
        assert!(heard.items.is_empty(), "{end}");
        let text = heard.end().clone().unwrap_err().to_string();
        assert!(
            text.contains("Acorn") && text.contains("last") && !text.contains("first"),
            "{text}"
        );
    }
    // Endless messages make a short problem.
    let long = Acorn::new("head -c 3000000 /dev/zero | tr '\\0' a >&2; exit 1").scan();
    let size = long.end().clone().unwrap_err().to_string().len();
    assert!(size > 100 && size < 10_000, "{size} bytes");
}

// spec: docs/specs/plugins.md#8
#[test]
fn timeout_and_cancel_stop_descendants() {
    for cancel in [true, false] {
        let acorn = Acorn::new("sleep 300 & echo $! > new; mv new ready; wait");
        if !cancel {
            acorn.change("60000", "1500");
        }
        let (token, ready) = (Cancel::default(), acorn.path("ready"));
        let heard = thread::scope(|scope| {
            let job = scope.spawn(|| acorn.scan_until(&token));
            // The time can be over before the shell came so far.
            until("start", || ready.exists() || job.is_finished());
            if cancel {
                token.cancel()
            }
            job.join().unwrap()
        });
        let text = heard.end().clone().unwrap_err().to_string();
        assert!(text.contains(if cancel { "cancelled" } else { "timed out" }), "{text}");
        if let Ok(pid) = fs::read_to_string(&ready) {
            let pid = pid.trim().parse::<i32>().unwrap();
            // SAFETY: signal 0 only asks whether the process is there.
            until("end", || unsafe { libc::kill(pid, 0) } != 0);
        }
    }
}

// spec: docs/specs/plugins.md#8
#[test]
fn a_helper_that_stays_holds_up_nobody() {
    // It keeps the output of the program open. The last line needs no end.
    let acorn = Acorn::new(
        r#"sleep 300 & echo $! > helper; echo '{"unsure":["acorn:ferry"]}'; printf '"complete"'"#,
    );
    let start = Instant::now();
    let heard = acorn.scan();
    assert_eq!(heard.end(), &Ok(()));
    let unsure = Batch::Unsure(vec![ItemId::new("acorn:ferry")]);
    assert_eq!(heard.items, [unsure, Batch::Complete]);
    // The limit of the plugin is a minute.
    assert!(start.elapsed() < Duration::from_secs(50));
    let helper = fs::read_to_string(acorn.path("helper")).unwrap();
    // SAFETY: a plain system call about a process of this test.
    unsafe { libc::kill(helper.trim().parse().unwrap(), libc::SIGKILL) };
}

#[test]
fn a_preview_arrives_before_the_program_ends_and_owns_its_actions() {
    let acorn = Acorn::new(
        r#"echo '{"doc":{"blocks":[{"block":"rows","rows":[{"text":"Connect","to":{"action":{"id":"connect","label":"Connect"}}}]}]}}'
while ! test -f seen; do sleep 0.02; done"#,
    );
    let (tx, rx) = std::sync::mpsc::channel();
    let seen = acorn.path("seen");
    let sink = Sink::new(Cancel::default(), move |event| match event {
        Event::Item(doc) => {
            fs::write(&seen, "").unwrap();
            tx.send(doc).unwrap();
        }
        Event::Done(done) => done.unwrap(),
    });
    acorn.load().preview(&item("x", "host"), "a", sink);
    let Block::Rows { rows, .. } = &rx.recv().unwrap().blocks[0] else { panic!("no rows") };
    let Some(Link::Action(action)) = &rows[0].to else { panic!("no action") };
    assert_eq!(action.plugin, "acorn");
}

// spec: docs/specs/plugins.md#1
#[test]
fn declarations_are_per_item_and_never_execute_the_program() {
    let acorn = Acorn::new("touch ran");
    acorn.change(
        "load = \"on-open\"\n",
        r##"load = "on-open"
when = "#green"
[[actions]]
when = "lang:rust"
id = "test"
label = "Test"
[[create]]
when = "kind:repo"
id = "new"
label = "Create"
result = "{path}/{branch}"
fields = [{ id = "branch", label = "Branch", required = true }]
"##,
    );
    let plugin = acorn.load();
    let other = item("ferry", "repo");
    let repo = Item {
        path: Some("/acorn".to_string()),
        tags: vec!["green".to_string()],
        facts: values([("lang", "Rust")]),
        ..item("acorn", "repo")
    };
    assert_eq!(plugin.info().name, "Acorn");
    assert_eq!(plugin.tabs(&repo)[0].load, Load::OnOpen);
    assert!(plugin.tabs(&other).is_empty());
    assert_eq!(plugin.actions(&repo)[0].id, "test");
    assert!(plugin.actions(&other).is_empty());
    assert!(plugin.creators(None).is_empty());
    assert_eq!(plugin.creators(Some(&repo))[0].id, "new");
    assert_eq!(plugin.outlook(Some(&repo), "new", &Values::new()).wrong[0].0, "branch");
    let ready = plugin.outlook(Some(&repo), "new", &values([("branch", "main")]));
    assert_eq!(ready, Outlook { result: "/acorn/main".to_string(), wrong: Vec::new() });
    assert!(!acorn.path("ran").exists());
    acorn.change("protocol = 1", "protocol = 77");
    assert!(External::load(acorn.0.path()).err().unwrap().to_string().contains("77"));
}

// spec: docs/specs/plugins.md#9
#[test]
fn a_mistake_in_a_manifest_stays_visible() {
    let root = tempdir().unwrap();
    let dir = root.path().join("acorn");
    fs::create_dir(&dir).unwrap();
    for (extra, cause) in [
        ("typo=true", "typo"),
        ("[[actions]]\nid='a'\nlabel='A'\nfields=[{id='x',label='X',typo=true}]", "typo"),
        ("[[previews]]\nid='a'\ntitle='A'\ntypo=true", "typo"),
        ("[[actions]]\nid='a'\nlabel='A'\ntypo=true", "typo"),
        ("[[create]]\nid='a'\nlabel='A'\ntypo=true", "typo"),
        ("[[actions]]\nid='a'\nlabel='A'\n[[create]]\nid='a'\nlabel='A'", "duplicate action"),
        ("[[actions]]\nid='a'\nlabel='A'\nresult='x'", "unknown field `result`"),
    ] {
        let text = format!("id='acorn'\nname='Acorn'\nprotocol=1\nrun=['false']\n{extra}");
        fs::write(dir.join("plugin.toml"), text).unwrap();
        let info = discovery::discover(root.path(), [])[0].info();
        assert_eq!(info.id, "acorn");
        let problem = info.problem.unwrap().to_string();
        assert!(problem.contains(cause), "{problem}");
    }
    // The second one with an id does not take the place of the first.
    fs::write(dir.join("plugin.toml"), "id='acorn'\nname='A'\nprotocol=1\nrun=['x']").unwrap();
    fs::create_dir(root.path().join("twin")).unwrap();
    fs::copy(dir.join("plugin.toml"), root.path().join("twin/plugin.toml")).unwrap();
    let problems = discovery::discover(root.path(), []).into_iter().map(|one| one.info().problem);
    let problems = problems.map(|one| one.map(|one| one.title)).collect::<Vec<_>>();
    assert_eq!(problems, [None, Some("Duplicate plugin id acorn".to_string())]);
}

// spec: docs/specs/plugins.md#13
#[test]
fn a_folder_takes_the_id_of_nobody_else() {
    let root = tempdir().unwrap();
    for id in ["acorn", "ferry", "app", "yours"] {
        let dir = root.path().join(id);
        fs::create_dir(&dir).unwrap();
        let text = format!("id='{id}'\nname='A'\nprotocol=1\nrun=['false']");
        fs::write(dir.join("plugin.toml"), text).unwrap();
    }
    let built_in = ["ferry".to_string()];
    let found = discovery::discover(root.path(), built_in).into_iter().map(|one| one.info());
    let wrong = found.filter_map(|info| Some((info.id, info.problem?.to_string())));
    let wrong = wrong.collect::<Vec<_>>();
    let has = |at: usize, id: &str, why: &str| wrong[at].0 == id && wrong[at].1.contains(why);
    assert_eq!(wrong.len(), 3, "{wrong:?}");
    assert!(has(0, "app", "for itself") && has(1, "ferry", "Duplicate"), "{wrong:?}");
    assert!(has(2, "yours", "for itself"), "{wrong:?}");
}

#[test]
fn suggestions_use_the_program_and_current_settings() {
    let plugin = Acorn::new(
        r#"case "$request" in
  *'"settings":{"color":"green"}'*'"ask":"suggest"'*) echo '{"suggestions":[{"value":"ferry"}]}';;
  *) exit 1;;
esac"#,
    );
    let loaded = plugin.load();
    loaded.configure(&json!({"color":"green"})).unwrap();
    let heard = hear(&Cancel::default(), |sink| {
        loaded.suggest(None, "new", "host", &Values::new(), sink);
    });
    assert_eq!(heard.last().unwrap(), [Suggestion::new("ferry")]);
}

fn fleet_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/ssh-fleet")
}

#[test]
fn ssh_status_waits_until_tab_open() {
    let plugin = External::load(&fleet_folder()).unwrap();
    for kind in ["host", "service"] {
        assert_eq!(plugin.tabs(&item("ssh:acorn", kind))[0].load, Load::OnOpen);
    }
}

/// The program itself, with a home folder and an inventory of its own.
fn fleet(home: &Path, request: Value) -> String {
    let mut command = std::process::Command::new("ruby");
    command.arg("fleet.rb").current_dir(fleet_folder()).env("HOME", home);
    let input = format!("{request}\n").into_bytes();
    let task =
        crate::run::Task { input, ..crate::run::Task::new(command, Duration::from_secs(60)) };
    String::from_utf8(task.run().unwrap()).unwrap()
}

#[test]
fn fleet_reads_odd_files() {
    let home = tempdir().unwrap();
    fs::create_dir(home.path().join(".ssh")).unwrap();
    let config = "Host acorn\nHost bob's-box ferry\nHost tidepool # 'the big one\n";
    fs::write(home.path().join(".ssh/config"), config).unwrap();
    for empty in ["", "  "] {
        let ask = json!({"protocol": 1, "ask": "scan", "settings": {"inventory": empty}});
        let said = fleet(home.path(), ask);
        for host in ["ssh:acorn", "ssh:ferry", "ssh:tidepool"] {
            assert!(said.contains(host), "{host}: {said}");
        }
        assert!(!said.contains("bob") && !said.contains("failed"), "{said}");
    }
}

#[test]
fn fleet_adds_a_host_that_only_a_comment_names() {
    let home = tempdir().unwrap();
    let inventory = home.path().join("fleet.txt");
    fs::write(&inventory, "# lantern\nprod ferry#note\n").unwrap();
    for (host, answer) in [("lantern", "finished"), ("lantern", "already"), ("ferry", "already")] {
        let ask = json!({
            "protocol": 1, "ask": "run", "action": "add",
            "settings": { "inventory": inventory },
            "values": { "environment": "prod", "host": host },
        });
        assert!(fleet(home.path(), ask).contains(answer), "{host}");
    }
    let text = fs::read_to_string(&inventory).unwrap();
    assert_eq!(text, "# lantern\nprod ferry#note\nprod lantern\n");
}

// spec: docs/specs/plugins.md#1
#[test]
fn a_program_gets_a_list_and_a_search_as_one_question() {
    let acorn = Acorn::new("printf '%s\\n' \"$request\" > asked");
    let asked = || {
        let text = fs::read_to_string(acorn.path("asked")).unwrap();
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let scan = Scan { source: "acorn".to_string(), options: json!({}), ..Scan::default() };
    let question = |search: Value| {
        json!({ "protocol": 1, "settings": null, "ask": "scan", "scan": {
            "source": "acorn", "options": {}, "changed": [], "search": search, "fresh": false,
        }})
    };
    hear(&Cancel::default(), |sink| acorn.load().scan(&scan, sink)).last().unwrap_err();
    assert_eq!(asked(), question(Value::Null));
    hear(&Cancel::default(), |sink| acorn.load().search(&scan, "tide", sink)).last().unwrap_err();
    assert_eq!(asked(), question(json!("tide")));
}
