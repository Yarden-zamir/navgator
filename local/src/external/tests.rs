use super::*;
use navgator_core::item::ItemId;
use std::{
    thread,
    time::{Duration, Instant},
};
use tempfile::{tempdir, TempDir};

/// On a busy Mac a shell alone can need seconds to start.
fn fixture(protocol: u32, body: &str) -> TempDir {
    fixture_for(60_000, protocol, body)
}

fn fixture_for(limit: u32, protocol: u32, body: &str) -> TempDir {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("plugin.toml"),
        format!(
            r#"
id="acorn"
name="Acorn"
run=["sh","test.sh"]
protocol={protocol}
timeout_ms={limit}
[source]
type="object"
[[previews]]
id="a"
title="Status"
load="on-open"
"#
        ),
    )
    .unwrap();
    fs::write(
        dir.path().join("test.sh"),
        format!("read -r request\n{body}\n"),
    )
    .unwrap();
    dir
}
#[test]
fn no_partial_scan_and_last_diagnostic() {
    for end in [
        "echo invalid",
        "exit 9",
        r#"echo '{"failed":{"title":"offline"}}'"#,
    ] {
        let dir = fixture(
            1,
            &format!(
                r#"
echo '"complete"'; echo first >&2; echo last >&2; {end}"#
            ),
        );
        let plugin = External::load(dir.path()).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        plugin.scan(
            &Scan::default(),
            Sink::new(Cancel::default(), move |e| tx.send(e).unwrap()),
        );
        let Event::Done(Err(problem)) = rx.recv().unwrap() else {
            panic!("published a failed scan")
        };
        let text = problem.to_string();
        assert!(
            text.contains("Acorn") && text.contains("last") && !text.contains("first"),
            "{text}"
        );
    }
    let dir = fixture(77, "touch ran");
    assert!(External::load(dir.path())
        .err()
        .unwrap()
        .to_string()
        .contains("77"));
    assert!(!dir.path().join("ran").exists());
}
/// Wait for the event itself, however busy the Mac is.
fn until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(60), "no {what}");
        thread::sleep(Duration::from_millis(3));
    }
}

#[test]
fn timeout_and_cancel_stop_descendants() {
    for cancel in [true, false] {
        let limit = if cancel { 60_000 } else { 1_500 };
        let body = "sleep 300 & echo $! > new; mv new ready; wait";
        let dir = fixture_for(limit, 1, body);
        let plugin = External::load(dir.path()).unwrap();
        let token = Cancel::default();
        let other = token.clone();
        let job = thread::spawn(move || {
            plugin.exchange(
                Ask::Scan {
                    scan: Scan::default(),
                },
                &other,
                Some,
            )
        });
        let ready = dir.path().join("ready");
        // The time can be over before the shell came so far.
        until("start", || ready.exists() || job.is_finished());
        if cancel {
            token.cancel()
        }
        let err = job.join().unwrap().unwrap_err().to_string();
        assert!(
            err.contains(if cancel { "cancelled" } else { "timed out" }),
            "{err}"
        );
        if let Ok(pid) = fs::read_to_string(&ready) {
            let pid = pid.trim().parse::<i32>().unwrap();
            // SAFETY: signal 0 only asks whether the process is there.
            until("end", || unsafe { libc::kill(pid, 0) } != 0);
        }
    }
}
#[test]
fn a_helper_that_stays_holds_up_nobody() {
    // It keeps the output of the program open.
    let body = r#"sleep 300 & echo $! > helper; echo '{"put":[]}'; echo '"done"'"#;
    let dir = fixture(1, body);
    let plugin = External::load(dir.path()).unwrap();
    let start = Instant::now();
    let ask = Ask::Scan {
        scan: Scan::default(),
    };
    let answers = plugin.exchange(ask, &Cancel::default(), Some).unwrap();
    assert_eq!(answers, [Answer::Put(vec![])]);
    // The limit of the plugin is a minute.
    assert!(start.elapsed() < Duration::from_secs(50));
    let helper = fs::read_to_string(dir.path().join("helper")).unwrap();
    // SAFETY: a plain system call about a process of this test.
    unsafe { libc::kill(helper.trim().parse().unwrap(), libc::SIGKILL) };
}

#[test]
fn a_program_can_say_where_it_could_not_look() {
    let dir = fixture(
        1,
        r#"echo '{"unsure":["acorn:ferry"]}'; printf '"complete"'"#,
    );
    let plugin = External::load(dir.path()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    plugin.scan(
        &Scan::default(),
        Sink::new(Cancel::default(), move |e| tx.send(e).unwrap()),
    );
    let batches = rx.iter().map_while(|event| match event {
        Event::Item(batch) => Some(batch),
        Event::Done(result) => {
            result.unwrap();
            None
        }
    });
    let unsure = Batch::Unsure(vec![ItemId::new("acorn:ferry")]);
    assert_eq!(batches.collect::<Vec<_>>(), [unsure, Batch::Complete]);
}

#[test]
fn partial_preview_arrives_before_the_process_finishes() {
    let dir = fixture(
        1,
        r#"
echo '{"doc":{"blocks":[]}}'; while ! test -f acknowledged; do sleep 0.02; done"#,
    );
    let plugin = External::load(dir.path()).unwrap();
    let path = dir.path().join("acknowledged");
    let (tx, rx) = std::sync::mpsc::channel();
    plugin.preview(
        &Item::new(ItemId::new("x"), "repo", "x"),
        "a",
        Sink::new(Cancel::default(), move |event| match event {
            Event::Item(_) => fs::write(&path, "").unwrap(),
            Event::Done(done) => tx.send(done).unwrap(),
        }),
    );
    rx.recv().unwrap().unwrap();
}

#[test]
fn declarations_are_per_item_and_never_execute_the_program() {
    let dir = fixture(1, "touch ran");
    let path = dir.path().join("plugin.toml");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(
        &path,
        format!(
            r##"{text}
when="#green"
[[actions]]
when="lang:rust"
id="test"
label="Test"
[[create]]
when="kind:repo"
id="new"
label="Create"
result="{{path}}/{{branch}}"
fields=[{{id="branch",label="Branch",required=true}}]
"##
        ),
    )
    .unwrap();
    let p = External::load(dir.path()).unwrap();
    let mut repo = Item::new(ItemId::new("acorn"), "repo", "Acorn");
    repo.path = Some("/acorn".into());
    let mut other = repo.clone();
    other.id = ItemId::new("ferry");
    repo.tags.push("green".into());
    repo.facts.insert("lang".into(), "Rust".into());
    assert_eq!(p.info().name, "Acorn");
    assert_eq!(p.tabs(&repo)[0].load, Load::OnOpen);
    assert!(p.tabs(&other).is_empty());
    assert_eq!(p.actions(&repo)[0].id, "test");
    assert!(p.actions(&other).is_empty());
    assert!(p.creators(None).is_empty());
    assert_eq!(p.creators(Some(&repo))[0].id, "new");
    let missing = p.outlook(Some(&repo), "new", &Values::new());
    assert_eq!(missing.wrong[0].0, "branch");
    let values = Values::from([("branch".into(), "main".into())]);
    let ready = p.outlook(Some(&repo), "new", &values);
    assert!(ready.wrong.is_empty());
    assert_eq!(ready.result, "/acorn/main");
    assert!(!dir.path().join("ran").exists());
}

#[test]
fn discovery_keeps_errors_even_without_a_source() {
    for extra in [
        "typo=true",
        "[[actions]]\nid='a'\nlabel='A'\nfields=[{id='x',label='X',typo=true}]",
        "[[previews]]\nid='a'\ntitle='A'\ntypo=true",
        "[[actions]]\nid='a'\nlabel='A'\ntypo=true",
        "[[create]]\nid='a'\nlabel='A'\ntypo=true",
    ] {
        let root = tempdir().unwrap();
        let dir = root.path().join("acorn");
        fs::create_dir(&dir).unwrap();
        fs::write(
            dir.join("plugin.toml"),
            format!("id='acorn'\nname='Acorn'\nprotocol=1\nrun=['false']\n{extra}"),
        )
        .unwrap();
        let plugins = discovery::discover(root.path());
        let info = plugins[0].info();
        assert_eq!(info.id, "acorn");
        let problem = info.problem.unwrap();
        assert!(problem.to_string().contains("typo"), "{problem}");
    }
}

#[test]
fn live_actions_belong_to_the_preview_plugin() {
    let dir = fixture(
        1,
        r#"echo '{"doc":{"blocks":[{"block":"rows","rows":[{"text":"Connect","to":{"action":{"id":"connect","label":"Connect"}}}]}]}}'"#,
    );
    let p = External::load(dir.path()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    p.preview(
        &Item::new(ItemId::new("x"), "host", "x"),
        "a",
        Sink::new(Cancel::default(), move |event| tx.send(event).unwrap()),
    );
    let Event::Item(doc) = rx.recv().unwrap() else {
        panic!("missing document")
    };
    let Block::Rows { rows, .. } = &doc.blocks[0] else {
        panic!("missing rows")
    };
    let Some(Link::Action(action)) = &rows[0].to else {
        panic!("missing action")
    };
    assert_eq!(action.plugin, "acorn");
}

#[test]
fn suggestions_use_the_program_and_current_settings() {
    let dir = fixture(
        1,
        r#"
case "$request" in
  *'"settings":{"color":"green"}'*'"ask":"suggest"'*) echo '{"suggestions":[{"value":"ferry"}]}';;
  *) exit 1;;
esac"#,
    );
    let p = External::load(dir.path()).unwrap();
    p.configure(&serde_json::json!({"color":"green"})).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    p.suggest(
        None,
        "new",
        "host",
        &Values::new(),
        Sink::new(Cancel::default(), move |event| tx.send(event).unwrap()),
    );
    let Event::Item(suggestions) = rx.recv().unwrap() else {
        panic!("missing suggestions")
    };
    assert_eq!(suggestions[0].value, "ferry");
}

#[test]
fn ssh_status_waits_until_tab_open() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/ssh-fleet");
    let p = External::load(&dir).unwrap();
    for kind in ["host", "service"] {
        let item = Item::new(ItemId::new("ssh:acorn"), kind, "Acorn");
        assert_eq!(p.tabs(&item)[0].load, Load::OnOpen);
    }
}

/// The program itself, with a home folder and an inventory of its own.
fn fleet(home: &Path, request: &serde_json::Value) -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugins/ssh-fleet");
    let mut child = std::process::Command::new("ruby")
        .arg("fleet.rb")
        .current_dir(dir)
        .env("HOME", home)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    std::io::Write::write_all(&mut input, format!("{request}\n").as_bytes()).unwrap();
    drop(input);
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

#[test]
fn fleet_reads_odd_files() {
    let home = tempdir().unwrap();
    fs::create_dir(home.path().join(".ssh")).unwrap();
    let config = "Host acorn\nHost bob's-box ferry\nHost tidepool # 'the big one\n";
    fs::write(home.path().join(".ssh/config"), config).unwrap();
    let scan = |inventory: &str| {
        let settings = serde_json::json!({ "inventory": inventory });
        let ask = serde_json::json!({"protocol": 1, "ask": "scan", "settings": settings});
        fleet(home.path(), &ask)
    };
    for empty in ["", "  "] {
        let said = scan(empty);
        assert!(!said.contains("failed"), "{said}");
        for host in ["ssh:acorn", "ssh:ferry", "ssh:tidepool"] {
            assert!(said.contains(host), "{host}: {said}");
        }
        assert!(!said.contains("bob"), "{said}");
    }
}

#[test]
fn fleet_adds_a_host_that_only_a_comment_names() {
    let home = tempdir().unwrap();
    let inventory = home.path().join("fleet.txt");
    fs::write(&inventory, "# lantern\nprod ferry#note\n").unwrap();
    let add = |host: &str| {
        let ask = serde_json::json!({
            "protocol": 1, "ask": "run", "action": "add",
            "settings": { "inventory": inventory },
            "values": { "environment": "prod", "host": host },
        });
        fleet(home.path(), &ask)
    };
    assert!(add("lantern").contains("finished"));
    assert!(add("lantern").contains("already"));
    assert!(add("ferry").contains("already"));
    let text = fs::read_to_string(&inventory).unwrap();
    assert_eq!(text, "# lantern\nprod ferry#note\nprod lantern\n");
}

#[test]
fn long_messages_of_a_program_make_a_short_problem() {
    let body = "head -c 3000000 /dev/zero | tr '\\0' a >&2; exit 1";
    let dir = fixture(1, body);
    let plugin = External::load(dir.path()).unwrap();
    let ask = Ask::Scan {
        scan: Scan::default(),
    };
    let problem = plugin.exchange(ask, &Cancel::default(), Some).unwrap_err();
    let size = problem.to_string().len();
    assert!(size > 100 && size < 10_000, "{size} bytes");
}
