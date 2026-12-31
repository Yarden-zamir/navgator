//! The checks of a branch, from GitHub Actions and from older services.

use super::*;
use crate::github::readme::encode;

struct Check<'a> {
    name: &'a str,
    state: State,
    about: String,
    url: Option<&'a str>,
}

/// What failed comes first, then what still runs.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum State {
    Failed,
    Running,
    Passed,
    Skipped,
}

impl State {
    /// REST has small letters and GraphQL has large ones.
    fn read(word: Option<&str>) -> Self {
        match word.unwrap_or_default().to_ascii_lowercase().as_str() {
            "success" => Self::Passed,
            "neutral" | "skipped" | "stale" => Self::Skipped,
            "pending" | "expected" | "" => Self::Running,
            _ => Self::Failed,
        }
    }

    fn look(self) -> (&'static str, Tone, &'static str) {
        match self {
            Self::Failed => ("\u{f467}", Tone::Bad, "failed"),
            Self::Running => ("\u{f43a}", Tone::Wait, "running"),
            Self::Passed => ("\u{f42e}", Tone::Good, "passed"),
            Self::Skipped => ("\u{f444}", Tone::Quiet, "skipped"),
        }
    }
}

impl Desk<'_> {
    pub fn checks(&self, full: &str, branch: Option<&str>) -> Result<(), Fault> {
        // `HEAD` is the default branch.
        let at = encode(branch.unwrap_or("HEAD")).replace('/', "%2F");
        let commit = format!("repos/{}/commits/{at}", full.to_lowercase());
        // Some services report in the old way.
        let asks = ["check-runs", "status"].map(|kind| {
            let path = format!("{commit}/{kind}?per_page=100");
            Ask::rest(format!("No checks of {full}"), path).or_nothing(branch.is_some())
        });
        let doc = |answers: &[Option<Value>]| match (answers, branch) {
            ([Some(runs), Some(states)], Some(branch)) if runs.is_null() || states.is_null() => {
                Some(Doc::of([Block::note(format!("The branch {branch} is not on GitHub"))]))
            }
            ([Some(runs), Some(states)], branch) => {
                Some(document(branch.unwrap_or("the default branch"), full, runs, states))
            }
            _ => None,
        };
        self.show(&asks, doc).map(drop)
    }
}

fn document(place: &str, full: &str, runs: &Value, states: &Value) -> Doc {
    let all = runs["check_runs"].list();
    let states = states["statuses"].list();
    let mut checks = all.iter().map(run).chain(states.iter().map(status)).collect::<Vec<_>>();
    if checks.is_empty() {
        return Doc::of([Block::note(format!("No checks ran on {place}"))]);
    }
    checks.sort_by_key(|check| check.state);
    let counts = checks.chunk_by(|one, next| one.state == next.state).map(|same| {
        let (icon, _, word) = same[0].state.look();
        Fact::new(icon, format!("{} {word}", same.len()))
    });
    let facts = Block::facts(std::iter::once(Fact::new("\u{f418}", place)).chain(counts));
    let rows = checks.iter().map(|check| {
        let (icon, tone, _) = check.state.look();
        let row = Row::new(icon, check.name).about(&check.about).tone(tone);
        row.to(check.url.map(Link::url))
    });
    let total = runs["total_count"].count();
    let more = rest(total, all.len(), format!("{}/actions", page(full)));
    Doc::of([facts, Block::rows("", rows)].into_iter().chain(more))
}

fn run(run: &Value) -> Check<'_> {
    let ended = run["status"].as_str().is_some_and(|state| state.eq_ignore_ascii_case("completed"));
    let took = match (run["started_at"].time(), run["completed_at"].time()) {
        (Some(start), Some(end)) if end > start => long(end - start),
        _ => String::new(),
    };
    Check {
        name: run["name"].text().unwrap_or_default(),
        state: State::read(ended.then(|| run["conclusion"].as_str().unwrap_or("neutral"))),
        about: took,
        url: run["html_url"].text(),
    }
}

fn status(one: &Value) -> Check<'_> {
    Check {
        name: one["context"].text().unwrap_or_default(),
        state: State::read(one["state"].as_str()),
        about: one["description"].text().unwrap_or_default().to_string(),
        url: one["target_url"].text(),
    }
}

/// How long something took, such as `2m 5s`.
fn long(seconds: i64) -> String {
    match seconds {
        ..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m {}s", seconds / 60, seconds % 60),
        _ => format!("{}h {}m", seconds / 3_600, seconds % 3_600 / 60),
    }
}
