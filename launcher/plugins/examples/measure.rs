//! How long a look at real folders takes: `measure ~/code [CHANGED_PATH]`.
//! It prints numbers and no names.

use navgator_core::{
    memory::hear,
    plugin::{Batch, Cancel, Plugin, Scan},
};
use navgator_plugins::folders::Folders;
use navgator_product::kind;
use std::{collections::BTreeMap, env, time::Instant};

fn main() {
    let mut args = env::args().skip(1);
    let path = args.next().expect("a folder");
    let changed = args.next();
    let folders = Folders::default();
    let report = |name: &str, runs: usize, changed: Vec<String>, search: Option<String>| {
        let options = serde_json::json!({ "path": path });
        let scan = Scan { options, changed, ..Scan::default() };
        let mut kinds = BTreeMap::<String, usize>::new();
        let mut times = Vec::new();
        for _ in 0..runs {
            let start = Instant::now();
            let heard = hear(&Cancel::default(), |sink| match &search {
                Some(text) => folders.search(&scan, text, sink),
                None => folders.scan(&scan, sink),
            });
            times.push(start.elapsed());
            if let Err(problem) = heard.end() {
                println!("problem: {}", problem.title);
            }
            kinds.clear();
            let puts = heard.items.into_iter().filter_map(|batch| match batch {
                Batch::Put(items) => Some(items),
                _ => None,
            });
            for item in puts.flatten() {
                *kinds.entry(item.kind).or_default() += 1;
            }
        }
        times.sort();
        let (median, worst) = (times[runs / 2], times[runs - 1]);
        println!("{name}: median {median:.1?}, worst {worst:.1?}, {kinds:?}");
    };
    report("first look", 1, Vec::new(), None);
    report("full look", 21, Vec::new(), None);
    if let Some(changed) = changed {
        report("one repo", 21, vec![changed], None);
    }
    report("branches", 21, Vec::new(), Some(format!("kind:{} fix", kind::BRANCH)));
}
