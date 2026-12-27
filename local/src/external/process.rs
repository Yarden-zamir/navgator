//! One question to the program of a plugin. The runner keeps the time limit,
//! also when the program reads nothing or leaves a helper behind.
use super::External;
use crate::run::{End, Task};
use navgator_core::{
    plugin::{Answer, Ask, Cancel, Request, PROTOCOL},
    problem::Problem,
};
use std::{cell::RefCell, process::Command, time::Duration};

const LARGEST: usize = 64 << 20;

/// Reads the answers while they come, one in each line.
struct Reader<F> {
    early: F,
    /// Bytes that are read.
    at: usize,
    answers: Vec<Answer>,
    done: bool,
    /// The first mistake. What comes after it does not count.
    wrong: Option<String>,
}

impl<F: Fn(Answer) -> Option<Answer>> Reader<F> {
    fn new(early: F) -> Self {
        Self {
            early,
            at: 0,
            answers: Vec::new(),
            done: false,
            wrong: None,
        }
    }

    /// `out` is everything so far. Without a line end, the last line may grow.
    fn read(&mut self, out: &[u8], ended: bool) {
        while self.wrong.is_none() && self.at < out.len() {
            let rest = &out[self.at..];
            let size = match rest.iter().position(|byte| *byte == b'\n') {
                Some(end) => end + 1,
                None if ended => rest.len(),
                None => return,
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
        let request = Request {
            protocol: PROTOCOL,
            settings: self
                .settings
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            ask,
        };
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
            command,
            limit: Duration::from_millis(m.timeout_ms),
            cancel: Some(cancel),
            say: &|line| *said.borrow_mut() = Some(line.to_string()),
            enough: &|out| {
                reader.borrow_mut().read(out, false);
                out.len() > LARGEST
            },
            behind: false,
            input,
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
