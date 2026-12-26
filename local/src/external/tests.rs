use super::*;
use navgator_core::item::ItemId;
use std::{thread, time::Duration};
use tempfile::{tempdir, TempDir};

fn fixture(protocol: u32, body: &str) -> TempDir {
    let dir = tempdir().unwrap();
    fs::write(
        dir.path().join("plugin.toml"),
        format!(
            r#"
id="acorn"
name="Acorn"
run=["sh","test.sh"]
powers=["source","action","preview","create"]
protocol={protocol}
timeout_ms=400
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
case "$request" in
*'"ask":"info"'*) echo '{{"info":{{"id":"acorn","name":"Acorn"}}}}';;
*) echo '"complete"'; echo first >&2; echo last >&2; {end};;
esac"#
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
#[test]
fn timeout_and_cancel_stop_descendants() {
    for cancel in [true, false] {
        let dir = fixture(
            1,
            r#"
case "$request" in
*'"ask":"info"'*) echo '{"info":{"id":"acorn","name":"Acorn"}}';;
*) (sleep 0.7; touch leaked) & touch ready; wait;;
esac"#,
        );
        let plugin = External::load(dir.path()).unwrap();
        let token = Cancel::default();
        let other = token.clone();
        let job = thread::spawn(move || {
            plugin.call(
                Ask::Scan {
                    scan: Scan::default(),
                },
                &other,
            )
        });
        for _ in 0..100 {
            if dir.path().join("ready").exists() {
                break;
            }
            thread::sleep(Duration::from_millis(3));
        }
        assert!(dir.path().join("ready").exists());
        if cancel {
            token.cancel()
        }
        let err = job.join().unwrap().unwrap_err().to_string();
        assert!(
            err.contains(if cancel { "cancelled" } else { "timed out" }),
            "{err}"
        );
        thread::sleep(Duration::from_millis(750));
        assert!(!dir.path().join("leaked").exists());
    }
}
#[test]
fn menus_only_run_once_per_kind_and_settings() {
    let dir = fixture(
        1,
        r#"
echo "$request" >> calls
case "$request" in
*'"ask":"info"'*) echo '{"info":{"id":"acorn","name":"Acorn"}}';;
*'"ask":"tabs"'*) echo '{"tabs":[{"id":"a","title":"A"}]}';;
*) echo '{"actions":[{"id":"a","label":"A"}]}';;
esac"#,
    );
    let plugin = External::load(dir.path()).unwrap();
    for kind in ["repo", "repo", "folder"] {
        let item = Item::new(ItemId::new(kind), kind, "x");
        assert_eq!(plugin.info().id, "acorn");
        assert_eq!(plugin.tabs(&item).len(), 1);
        assert_eq!(plugin.actions(&item).len(), 1);
    }
    plugin.configure(&serde_json::json!({"key":"new"})).unwrap();
    plugin.actions(&Item::new(ItemId::new("x"), "repo", "x"));
    let calls = fs::read_to_string(dir.path().join("calls")).unwrap();
    assert_eq!(calls.lines().count(), 6);
    assert!(calls.contains("new"));
}

#[test]
fn partial_preview_arrives_before_the_process_finishes() {
    let dir = fixture(
        1,
        r#"
case "$request" in
*'"ask":"info"'*) echo '{"info":{"id":"acorn","name":"Acorn"}}';;
*) echo '{"doc":{"blocks":[]}}'; while ! test -f acknowledged; do sleep 0.02; done;;
esac"#,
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
fn discovery_keeps_the_handshake_error_for_the_source() {
    let dir = fixture(1, "echo 'missing inventory' >&2; exit 4");
    let plugin = discover(dir.path()).unwrap();
    assert_eq!(plugin.info().id, "acorn");
    let (tx, rx) = std::sync::mpsc::channel();
    plugin.scan(
        &Scan::default(),
        Sink::new(Cancel::default(), move |e| tx.send(e).unwrap()),
    );
    let Event::Done(Err(problem)) = rx.recv().unwrap() else {
        panic!("expected failure")
    };
    assert!(problem.to_string().contains("missing inventory"));
}
