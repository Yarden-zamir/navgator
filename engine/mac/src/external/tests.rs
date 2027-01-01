use super::*;
use crate::{
    desk::{until, Desk},
    run::Task,
};
use navgator_core::{
    item::ItemId,
    memory::{hear, Heard},
};
use serde_json::json;
use std::{fs, process::Command, thread, time::Duration};

/// A plugin whose program is a line of shell. It gets a minute, because on a
/// busy Mac a shell alone can need seconds to start.
fn acorn(body: &str, rest: &str) -> (Desk, External) {
    let desk = Desk::new();
    desk.put("test.sh", format!("read -r request\n{body}\n"));
    let head = "id = 'acorn'\nname = 'Acorn'\nprotocol = 1\nrun = ['sh', 'test.sh']";
    let limit = if rest.contains("timeout_ms") { "" } else { "timeout_ms = 60000" };
    desk.put("plugin.toml", format!("{head}\n{limit}\n{rest}"));
    let plugin = External::load(&desk.path("")).unwrap();
    (desk, plugin)
}

const SOURCE: &str = "[source]\ntype = 'object'";

fn scan(plugin: &External, cancel: &Cancel) -> Heard<Batch> {
    hear(cancel, |sink| plugin.scan(&Scan::default(), sink))
}

fn why<T>(heard: &Heard<T>) -> String {
    heard.end().as_ref().unwrap_err().to_string()
}

fn item(id: &str, kind: &str) -> Item {
    Item::new(ItemId::new(id), kind, "Acorn")
}

/// Ends with what the program started.
fn is_gone(desk: &Desk, name: &str) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    desk.text(name).is_none_or(|pid| unsafe { libc::kill(pid.trim().parse().unwrap(), 0) } != 0)
}

// spec: docs/specs/plugins.md#7,8
#[test]
fn a_program_that_goes_wrong_brings_nothing_and_says_why() {
    for (end, says) in [
        ("echo invalid", "invalid JSON"),
        ("exit 9", "9"),
        ("echo '\"done\"'; echo '\"done\"'", "after final"),
        (r#"echo '{"doc":{"blocks":[]}}'"#, "unexpected"),
        (r#"echo '{"failed":{"title":"offline"}}'"#, "offline"),
    ] {
        let body = format!("echo '\"complete\"'; echo first >&2; echo last >&2; {end}");
        let heard = scan(&acorn(&body, SOURCE).1, &Cancel::default());
        let text = why(&heard);
        assert!(heard.items.is_empty() && text.contains("Acorn") && text.contains(says), "{text}");
        assert!(says == "unexpected" || text.contains("last") && !text.contains("first"), "{text}");
    }
    // Endless messages make a short problem.
    let (_desk, long) = acorn("head -c 3000000 /dev/zero | tr '\\0' a >&2; exit 1", SOURCE);
    let size = why(&scan(&long, &Cancel::default())).len();
    assert!((100..10_000).contains(&size), "{size} bytes");
    for (limit, says) in [(60_000, "cancelled"), (1_500, "timed out")] {
        let body = "sleep 300 & echo $! > new; mv new ready; wait";
        let (desk, plugin) = acorn(body, &format!("timeout_ms = {limit}\n{SOURCE}"));
        let cancel = Cancel::default();
        let heard = thread::scope(|scope| {
            let job = scope.spawn(|| scan(&plugin, &cancel));
            // The time can be over before the shell came so far.
            until("start", || desk.text("ready").is_some() || job.is_finished());
            if limit == 60_000 {
                cancel.cancel();
            }
            job.join().unwrap()
        });
        assert!(why(&heard).contains(says), "{}", why(&heard));
        until("end", || is_gone(&desk, "ready"));
    }
}

// spec: docs/specs/plugins.md#1,8
#[test]
fn a_program_hears_one_question_and_its_answers_come_at_once() {
    // The helper keeps the output open, and the last line needs no end.
    let (desk, plugin) = acorn(
        r#"printf '%s\n' "$request" > asked
case "$request" in
  *'"ask":"scan"'*) sleep 300 & echo $! > helper
    echo '{"unsure":["acorn:ferry"]}'; printf '"complete"';;
  *'"ask":"preview"'*)
    echo '{"doc":{"blocks":[{"block":"rows","rows":[{"text":"x","to":{"action":{"id":"go","label":"Go"}}}]}]}}'
    while ! test -f seen; do sleep 0.02; done;;
  *'"color":"green"'*) echo '{"suggestions":[{"value":"ferry"}]}';;
esac"#,
        &format!("{SOURCE}\n[[previews]]\nid = 'a'\ntitle = 'Status'"),
    );
    let options = json!({});
    let ask = Scan { source: "acorn".to_string(), options, ..Scan::default() };
    for search in [None, Some("tide")] {
        let heard = hear(&Cancel::default(), |sink| match search {
            None => plugin.scan(&ask, sink),
            Some(text) => plugin.search(&ask, text, sink),
        });
        let unsure = Batch::Unsure(vec![ItemId::new("acorn:ferry")]);
        assert_eq!((heard.end(), &heard.items[..]), (&Ok(()), &[unsure, Batch::Complete][..]));
        let helper = desk.text("helper").unwrap().trim().parse().unwrap();
        // SAFETY: a plain system call about a process of this test.
        unsafe { libc::kill(helper, libc::SIGKILL) };
        let asked = serde_json::from_str::<Value>(&desk.text("asked").unwrap()).unwrap();
        let scan = json!({"source": "acorn", "options": {}, "changed": [], "search": search, "fresh": false});
        assert_eq!(asked, json!({"protocol": 1, "settings": null, "ask": "scan", "scan": scan}));
    }
    // It waits for someone who saw it, so it never ends when it comes late.
    let (send, docs) = std::sync::mpsc::channel();
    let seen = desk.path("seen");
    let sink = Sink::new(Cancel::default(), move |event| match event {
        Event::Item(doc) => fs::write(&seen, "").map(|()| send.send(doc).unwrap()).unwrap(),
        Event::Done(done) => done.unwrap(),
    });
    plugin.preview(&item("x", "host"), "a", sink);
    let Block::Rows { rows, .. } = &docs.recv().unwrap().blocks[0] else { panic!("no rows") };
    let Some(Link::Action(action)) = &rows[0].to else { panic!("no action") };
    assert_eq!(action.plugin, "acorn");
    plugin.configure(&json!({"color": "green"})).unwrap();
    let ask = |sink| plugin.suggest(None, "new", "host", &Values::new(), sink);
    assert_eq!(hear(&Cancel::default(), ask).last().unwrap(), [Suggestion::new("ferry")]);
}

// spec: docs/specs/plugins.md#1
#[test]
fn declarations_are_per_item_and_never_execute_the_program() {
    let (desk, plugin) = acorn(
        "touch ran",
        r##"
[[previews]]
id = "a"
title = "Status"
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
    let other = item("ferry", "repo");
    let repo = Item {
        path: Some("/acorn".to_string()),
        tags: vec!["green".to_string()],
        facts: values([("lang", "Rust")]),
        ..item("acorn", "repo")
    };
    for (item, [tabs, actions]) in [(&repo, [1, 1]), (&other, [0, 0])] {
        assert_eq!((plugin.tabs(item).len(), plugin.actions(item).len()), (tabs, actions));
    }
    assert_eq!((plugin.creators(None).len(), plugin.creators(Some(&repo)).len()), (0, 1));
    assert_eq!(plugin.outlook(Some(&repo), "new", &Values::new()).wrong[0].0, "branch");
    let ready = plugin.outlook(Some(&repo), "new", &values([("branch", "main")]));
    assert_eq!(ready, Outlook { result: "/acorn/main".to_string(), wrong: Vec::new() });
    assert_eq!(desk.text("ran"), None);
}

// spec: docs/specs/plugins.md#9,13
#[test]
fn a_mistake_in_a_manifest_stays_visible() {
    let problem = |id: &str, extra: &str| {
        let desk = Desk::new();
        let text = format!("id='{id}'\nname='A'\nrun=['x']\n{extra}");
        for dir in ["a", "b"] {
            desk.put(&format!("{dir}/plugin.toml"), &text);
        }
        let found = discover(&desk.path(""), ["ferry".to_string()]);
        let all = found.iter().map(|one| one.info()).inspect(|info| assert_eq!(info.id, id));
        all.map(|info| info.problem.map_or("fine".to_string(), |it| it.to_string()))
            .collect::<Vec<_>>()
    };
    let action = "protocol=1\n[[actions]]\nid='a'\nlabel='A'\n";
    for (id, extra, first) in [
        ("acorn", "protocol=1", "fine"),
        ("acorn", "protocol=77", "77"),
        ("acorn", "protocol=1\ntypo=true", "typo"),
        ("acorn", "protocol=1\n[[previews]]\nid='a'\ntitle='A'\ntypo=true", "typo"),
        ("acorn", &format!("{action}typo=true"), "typo"),
        ("acorn", &format!("{action}fields=[{{id='x',label='X',typo=true}}]"), "typo"),
        ("acorn", &format!("{action}[[create]]\nid='a'\nlabel='A'"), "duplicate action"),
        ("acorn", &format!("{action}result='x'"), "unknown field `result`"),
        ("ferry", "protocol=1", "Duplicate plugin id ferry"),
        ("app", "protocol=1", "for itself"),
        ("yours", "protocol=1", "for itself"),
    ] {
        let all = problem(id, extra);
        assert!(all[0].contains(first), "{extra}: {all:?}");
        // The second one does not take the place of the first.
        assert!(all[1].contains("Duplicate plugin id"), "{all:?}");
    }
}

/// The example, with a home folder and an inventory of its own.
#[test]
fn the_fleet_reads_odd_files_and_adds_a_host_once() {
    let fleet = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins/ssh-fleet");
    let tabs = External::load(&fleet).unwrap().tabs(&item("ssh:acorn", "host"));
    assert_eq!(tabs[0].load, Load::OnOpen);
    let desk = Desk::new();
    let ask = |request: Value| {
        let mut command = Command::new("ruby");
        command.arg("fleet.rb").current_dir(&fleet).env("HOME", desk.path(""));
        let input = format!("{request}\n").into_bytes();
        let task = Task { input, ..Task::new(command, Duration::from_secs(60)) };
        String::from_utf8(task.run().unwrap()).unwrap()
    };
    desk.put(".ssh/config", "Host acorn\nHost bob's-box ferry\nHost tidepool # 'the big one\n");
    let said = ask(json!({"protocol": 1, "ask": "scan", "settings": {"inventory": " "}}));
    for (word, there) in
        [("ssh:acorn", true), ("ssh:ferry", true), ("ssh:tidepool", true), ("bob", false)]
    {
        assert_eq!(said.contains(word), there, "{word}: {said}");
    }
    let inventory = desk.put("fleet.txt", "# lantern\nprod ferry#note\n");
    for (host, answer) in [("lantern", "finished"), ("lantern", "already"), ("ferry", "already")] {
        let values = json!({"environment": "prod", "host": host});
        let said = ask(json!({"protocol": 1, "ask": "run", "action": "add",
            "settings": {"inventory": inventory}, "values": values}));
        assert!(said.contains(answer), "{host}: {said}");
    }
    assert_eq!(desk.text("fleet.txt").unwrap(), "# lantern\nprod ferry#note\nprod lantern\n");
}
