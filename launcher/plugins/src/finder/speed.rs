//! How long the user waits, and what it costs the Mac, here and for a key, the
//! Dock, the menus and a picture:
//! `cargo test --release -p navgator-plugins speed -- --ignored --nocapture`
//!
//! The first one makes up a home folder in memory, so it is the same on each
//! Mac. The second one reads the real one and writes only a temporary file.

use super::{fit_at, index::List, keep::Keeper, Wanted};
use crate::paths;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

const WORDS: &[&str] =
    &["invoice", "readme", "main.rs", "package", "tide", "report 2026", "src config", "zzqx"];

pub fn report(what: &str, count: usize, mut run: impl FnMut() -> usize) {
    let mut found = 0;
    let one = |_| {
        let start = Instant::now();
        found = run();
        start.elapsed()
    };
    let mut times = (0..count).map(one).collect::<Vec<Duration>>();
    times.sort();
    let at = |share: usize| times[(count - 1) * share / 100].as_secs_f64() * 1e3;
    println!("{what:<24} median {:6.2} ms, p95 {:6.2} ms, found {found}", at(50), at(95));
}

fn processor() -> Duration {
    // SAFETY: it fills a plain struct of ours.
    let usage = unsafe {
        let mut usage = std::mem::zeroed::<libc::rusage>();
        libc::getrusage(libc::RUSAGE_SELF, &mut usage);
        usage
    };
    let time = |time: libc::timeval| {
        Duration::new(time.tv_sec as u64, 0) + Duration::from_micros(time.tv_usec as u64)
    };
    time(usage.ru_utime) + time(usage.ru_stime)
}

/// 800,000 folders with 3,000,000 files that have 400,000 names.
fn made_up() -> List {
    const PARTS: &[&str] =
        &["tide", "harbor", "Acorn", "main", "report", "src", "config", "lantern", "Moon", "ferry"];
    let mut list = List::default();
    let part = |at: usize| PARTS[at % PARTS.len()];
    for at in 0..400_000 {
        let end = ["rs", "md", "pdf", "json"][at % 4];
        list.name(&format!("{}-{}{at}.{end}", part(at / 7), part(at / 3)));
    }
    let top = list.name("/home");
    list.folder(top, None, 0);
    for at in 1..800_000_u32 {
        let name = list.folders.len() as u32 * 7 % 400_000;
        list.folder(name, Some((at - 1) / 8), i64::from(at));
        let files = (0..3 + at % 2 + at % 4 / 3).map(|file| (at * 31 + file * 977) % 400_000);
        list.files.extend(files);
    }
    list
}

#[test]
#[ignore = "it measures, and checks nothing"]
fn speed_of_a_search() {
    let list = made_up();
    println!("{} files in {} folders", list.files.len(), list.folders.len());
    for text in ["tide", "acorn harbor", "report1234", "ferry config 77", "zzqx"] {
        let wanted = Wanted::of(text).small();
        let ask = super::Ask {
            words: &wanted.words,
            ends: &[],
            fit: fit_at,
            dull: super::is_dull,
            most: super::LOOKED,
        };
        report(text, 40, || list.view().search(&ask).len());
    }
}

#[test]
#[ignore = "it reads the whole home folder"]
fn speed_of_the_real_home() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("files.list");
    let keeper = Keeper::new(file.clone(), &paths::home());
    let measure = |what: &str, work: &dyn Fn()| {
        let (start, before) = (Instant::now(), processor());
        work();
        let (time, used) = (start.elapsed(), processor() - before);
        println!("{what:<24} {time:.2?}, {used:.2?} of a processor");
    };
    // It asks for the priority of the thread, which has to be its own.
    let apart = |work: &(dyn Fn() + Sync)| {
        std::thread::scope(|scope| {
            let thread = std::thread::Builder::new().name("navgator-speed".to_string());
            thread.spawn_scoped(scope, work).expect("a thread");
        });
    };
    measure("first list", &|| apart(&|| keeper.refresh()));
    let size = std::fs::metadata(&file).expect("the list").len();
    println!("{:<24} {:.1} MB", "on the disk", size as f64 / 1e6);
    for _ in 0..3 {
        std::thread::sleep(Duration::from_secs(5));
        measure("what changed since", &|| apart(&|| keeper.refresh()));
    }
    for text in WORDS {
        let wanted = Wanted::of(text).small();
        let find = || -> Vec<PathBuf> { super::by_list(wanted.clone(), &keeper).0 };
        report(text, 20, || find().len());
    }
    measure("a new list by dates", &|| apart(&|| keeper.look_again()));
}
