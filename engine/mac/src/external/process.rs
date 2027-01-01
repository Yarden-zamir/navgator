//! One question to the program of a plugin. The runner keeps the time limit,
//! also when the program reads nothing or leaves a helper behind.

// spec: docs/specs/plugins.md
use super::External;
use crate::run::{End, Task};
use navgator_core::{
    plugin::{Answer, Ask, Cancel, Request, PROTOCOL},
    problem::Problem,
    sync::Shared,
};
use std::{cell::RefCell, process::Command, time::Duration};

const LARGEST: usize = 64 << 20;

/// Reads the answers while they come, one in each line.
struct Reader<F> {
    early: F,
    /// Bytes that are read.
    at: usize,
    /// Up to here there was no line end after them.
    seen: usize,
    answers: Vec<Answer>,
    done: bool,
    /// The first mistake. What comes after it does not count.
    wrong: Option<String>,
}

impl<F: Fn(Answer) -> Option<Answer>> Reader<F> {
    fn new(early: F) -> Self {
        Self { early, at: 0, seen: 0, answers: Vec::new(), done: false, wrong: None }
    }

    /// `out` is everything so far. Without a line end, the last line may grow.
    fn read(&mut self, out: &[u8], ended: bool) {
        while self.wrong.is_none() && self.at < out.len() {
            let rest = &out[self.at..];
            let new = self.seen.max(self.at);
            let size = match out[new..].iter().position(|byte| *byte == b'\n') {
                Some(end) => new + end + 1 - self.at,
                None if ended => rest.len(),
                None => {
                    self.seen = out.len();
                    return;
                }
            };
            self.at += size;
            if let Err(wrong) = self.line(&rest[..size]) {
                self.wrong = Some(wrong);
            }
        }
    }

    fn line(&mut self, line: &[u8]) -> Result<(), String> {
        if self.done {
            return Err("output after final answer".to_string());
        }
        let answer = serde_json::from_slice::<Answer>(line)
            .map_err(|error| format!("invalid JSON answer: {error}"))?;
        self.done = matches!(answer, Answer::Done | Answer::Failed(_));
        if !matches!(answer, Answer::Done) {
            self.answers.extend((self.early)(answer));
        }
        Ok(())
    }
}

impl External {
    pub(super) fn exchange(
        &self,
        ask: Ask,
        cancel: &Cancel,
        early: impl Fn(Answer) -> Option<Answer>,
    ) -> Result<Vec<Answer>, Problem> {
        let m = &self.manifest;

        let problem = |reason: String| {
            Problem::new(format!("{} ({}) could not answer", m.name, m.id)).because(reason)
        };
        let request = Request { protocol: PROTOCOL, settings: self.settings.seen().clone(), ask };
        let mut input = serde_json::to_vec(&request).map_err(|e| problem(e.to_string()))?;
        input.push(b'\n');
        if cancel.is_cancelled() {
            return Err(problem("cancelled".into()));
        }
        let mut command = Command::new(&m.run[0]);
        command.args(&m.run[1..]).current_dir(&self.dir);
        let reader = RefCell::new(Reader::new(early));
        // Only the last one can explain a failure.
        let said = RefCell::new(None::<String>);
        let result = Task {
            cancel: Some(cancel),
            say: &|line| *said.borrow_mut() = Some(line.to_string()),
            enough: &|out| {
                reader.borrow_mut().read(out, false);
                out.len() > LARGEST
            },
            input,
            ..Task::new(command, Duration::from_millis(m.timeout_ms))
        }
        .run();
        let (mut reader, said) = (reader.into_inner(), said.into_inner());
        let fail = |why: String| match &said {
            Some(line) => problem(format!("{why} — {line}")),
            None => problem(why),
        };
        let (out, bad) = match result {
            Ok(out) if out.len() > LARGEST => return Err(fail("plugin output too large".into())),
            Ok(out) => (out, None),
            Err(End::Bad { status, out, .. }) => (out, Some(status)),
            Err(End::Cancelled) => return Err(fail("cancelled".into())),
            Err(End::Slow) => {
                return Err(fail(format!("timed out after {} ms", m.timeout_ms)));
            }
            Err(End::Missing) => return Err(problem(format!("{} is not installed", m.run[0]))),
            Err(End::NotStarted(error)) => return Err(problem(error.to_string())),
        };
        reader.read(&out, true);
        if let Some(wrong) = reader.wrong {
            return Err(fail(wrong));
        }
        let mut answers = reader.answers;
        if let Some(Answer::Failed(error)) = answers.last_mut() {
            error.title = format!("{}: {}", m.name, error.title);
            if let Some(last) = &said {
                let cause = error.cause.take().unwrap_or_default();
                error.cause = Some(format!("{cause} {last}").trim().to_string());
            }
            return Err(error.clone());
        }
        if let Some(status) = bad {
            return Err(fail(status.to_string()));
        }
        Ok(answers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dice::cases;

    // spec: docs/specs/plugins.md#7
    /// A long line comes in many parts, and each part is searched once.
    #[test]
    fn answers_do_not_depend_on_how_they_come() {
        let out = b"\"complete\"\n{\"say\":\"tide\"}\n\"done\"";
        cases(50, |dice| {
            let mut reader = Reader::new(Some);
            let mut at = 0;
            while at < out.len() {
                at = (at + 1 + dice.roll(9)).min(out.len());
                reader.read(&out[..at], false);
            }
            assert_eq!((reader.answers.len(), reader.done), (2, false));
            reader.read(out, true);
            assert!(reader.wrong.is_none() && reader.done);
        });
        // Only the new part is searched, so an end in the old one is not seen.
        let mut reader = Reader::new(Some);
        reader.read(b"\"comp", false);
        reader.read(b"\"co\np", false);
        assert!(reader.wrong.is_none());
    }
}
