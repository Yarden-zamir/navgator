//! How long a look at real folders takes: `measure ~/code [CHANGED_PATH]`.
//! It prints numbers and no names.

use navgator_core::{
    item::kind,
    plugin::{Batch, Cancel, Event, Plugin, Scan, Sink},
};
use navgator_local::folders::Folders;
use std::{
    collections::BTreeMap,
    env,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

fn main() {
    let mut args = env::args().skip(1);
    let path = args.next().expect("a folder");
    let changed = args.next();
    let folders = Folders::default();
    let look = |changed: Vec<String>, search: Option<String>| {
        let kinds = Arc::new(Mutex::new(BTreeMap::<String, usize>::new()));
        let count = Arc::clone(&kinds);
        let sink = Sink::new(Cancel::default(), move |event| match event {
            Event::Item(Batch::Put(items)) => {
                let mut count = count.lock().expect("no panic");
                for item in items {
                    *count.entry(item.kind).or_default() += 1;
                }
            }
            Event::Done(Err(problem)) => println!("problem: {}", problem.title),
            _ => {}
        });
        let scan = Scan {
            source: "measure".to_string(),
            options: serde_json::json!({ "path": path }),
            changed,
            search,
            fresh: false,
            trial: false,
        };
        let start = Instant::now();
        folders.scan(&scan, sink);
        let took = start.elapsed();
        let kinds = kinds.lock().expect("no panic").clone();
        (took, kinds)
    };
    let report =
        |name: &str, runs: usize, ask: &dyn Fn() -> (Duration, BTreeMap<String, usize>)| {
            let mut runs = (0..runs).map(|_| ask()).collect::<Vec<_>>();
            runs.sort_by_key(|(took, _)| *took);
            let (median, kinds) = &runs[runs.len() / 2];
            let worst = runs.last().expect("a run").0;
            println!("{name}: median {median:.1?}, worst {worst:.1?}, {kinds:?}");
        };
    report("first look", 1, &|| look(Vec::new(), None));
    report("full look", 21, &|| look(Vec::new(), None));
    if let Some(changed) = changed {
        report("one repo", 21, &|| look(vec![changed.clone()], None));
    }
    let branches = format!("kind:{} fix", kind::BRANCH);
    report("branches", 21, &|| look(Vec::new(), Some(branches.clone())));
}
