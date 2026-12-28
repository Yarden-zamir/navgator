//! The checks of a branch, from GitHub Actions and from older services.

use super::*;

impl Of<'_> {
    pub fn checks(&self, sink: &Sink<Doc>) -> Result<(), Fault> {
        // `HEAD` is the default branch.
        let at = self.branch.as_deref().unwrap_or("HEAD");
        let commit = format!(
            "repos/{}/commits/{}",
            self.full().to_lowercase(),
            encode(at).replace('/', "%2F")
        );
        let runs = format!("{commit}/check-runs?per_page=100");
        let states = format!("{commit}/status?per_page=100");
        let known = [&runs, &states].map(|path| self.api.known(path));
        let mut shown = None;
        if let [Some((runs, young)), Some((states, also_young))] = &known {
            let doc = self.checks_doc(at, runs, states);
            sink.put(doc.clone());
            shown = Some(doc);
            if *young && *also_young {
                return Ok(());
            }
        }
        let title = format!("No checks of {}", self.full());
        // Some services report in the old way.
        let answers = thread::scope(|scope| {
            let states = scope.spawn(|| self.api.ask(&title, &states, &sink.cancel));
            let runs = self.api.ask(&title, &runs, &sink.cancel);
            (runs, states.join().expect("the question does not panic"))
        });
        let doc = match answers {
            (Ok(runs), Ok(states)) => self.checks_doc(at, &runs, &states),
            (Err(fault), _) | (_, Err(fault)) => {
                let cause = fault.problem.cause.as_deref().unwrap_or_default();
                let unknown = fault.why == Why::Missing || cause.contains("No commit found");
                if !unknown || self.branch.is_none() {
                    let at = self.api.kept::<Value>(&runs).map(|kept| kept.at);
                    let known = shown.map(|doc| (doc, at));
                    return still(self.api, fault, known, sink);
                }
                Doc::of([note(&format!("The branch {at} is not on GitHub"))])
            }
        };
        if shown.as_ref() != Some(&doc) {
            sink.put(doc);
        }
        Ok(())
    }

    fn checks_doc(&self, at: &str, runs: &Value, states: &Value) -> Doc {
        let mut checks = Vec::new();
        for run in runs["check_runs"].as_array().into_iter().flatten() {
            let state = match run["status"].as_str() {
                Some("completed") => run["conclusion"].as_str().unwrap_or("neutral"),
                _ => "pending",
            };
            let time = |key: &str| run[key].as_str().and_then(time::parse);
            let took = match (time("started_at"), time("completed_at")) {
                (Some(start), Some(end)) if end > start => long(end - start),
                _ => String::new(),
            };
            let name = run["name"].as_str().unwrap_or_default();
            checks.push((name, state, took, run["html_url"].as_str()));
        }
        for one in states["statuses"].as_array().into_iter().flatten() {
            let state = one["state"].as_str().unwrap_or("pending");
            let name = one["context"].as_str().unwrap_or_default();
            let about = one["description"].as_str().unwrap_or_default();
            checks.push((name, state, about.to_string(), one["target_url"].as_str()));
        }
        let place = match at {
            "HEAD" => "the default branch",
            at => at,
        };
        if checks.is_empty() {
            return Doc::of([note(&format!("No checks ran on {place}"))]);
        }
        // What failed comes first, then what still runs.
        let look = |state: &str| match state {
            "success" => (2, "\u{f42e}", Tone::Good, "passed"),
            "neutral" | "skipped" | "stale" => (3, "\u{f444}", Tone::Quiet, "skipped"),
            "pending" => (1, "\u{f43a}", Tone::Wait, "running"),
            _ => (0, "\u{f467}", Tone::Bad, "failed"),
        };
        checks.sort_by_key(|(_, state, ..)| look(state).0);
        let mut counts = Vec::<(&str, &str, usize)>::new();
        for (_, state, ..) in &checks {
            let (_, icon, _, word) = look(state);
            match counts.last_mut().filter(|last| last.1 == word) {
                Some(last) => last.2 += 1,
                None => counts.push((icon, word, 1)),
            }
        }
        let mut facts = vec![fact("\u{f418}", place)];
        let counts = counts.into_iter();
        facts.extend(counts.map(|(icon, word, count)| fact(icon, format!("{count} {word}"))));
        let count = |list: &Value| list.as_array().map_or(0, Vec::len) as u64;
        let shown = count(&runs["check_runs"]);
        let total = runs["total_count"].as_u64().unwrap_or(shown);
        let rows = checks.into_iter().map(|(name, state, about, url)| {
            let (_, icon, tone, _) = look(state);
            row(icon, tone, name.to_string(), about, url)
        });
        let mut blocks = vec![
            Block::Facts { facts },
            Block::Rows {
                title: None,
                rows: rows.collect(),
            },
        ];
        blocks.extend(self.rest(total, shown, "/actions"));
        Doc { blocks }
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
