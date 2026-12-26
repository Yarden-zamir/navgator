//! Drain both pipes while writing stdin. Even a child that never reads its
//! request or leaves a grandchild holding a pipe must obey the deadline.
use super::External;
use navgator_core::{
    plugin::{Answer, Ask, Cancel, Request, PROTOCOL},
    problem::Problem,
};
use std::{
    io::{self, Read, Write},
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn read(pipe: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    pipe.take(limit + 1).read_to_end(&mut data)?;
    if data.len() as u64 > limit {
        return Err(io::Error::other("plugin output too large"));
    }
    Ok(data)
}

impl External {
    pub(super) fn call(&self, ask: Ask, cancel: &Cancel) -> Result<Vec<Answer>, Problem> {
        let m = &self.manifest;
        let problem = |reason: String| {
            Problem::new(format!("{} ({}) could not answer", m.name, m.id)).because(reason)
        };
        let request = Request {
            protocol: PROTOCOL,
            settings: self.settings.read().unwrap().clone(),
            ask,
        };
        let mut input = serde_json::to_vec(&request).map_err(|e| problem(e.to_string()))?;
        input.push(b'\n');
        if cancel.is_cancelled() {
            return Err(problem("cancelled".into()));
        }
        let mut child = Command::new(&m.run[0])
            .args(&m.run[1..])
            .current_dir(&self.dir)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| problem(e.to_string()))?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let writer = thread::spawn(move || stdin.write_all(&input));
        let output = thread::spawn(move || read(stdout, 64 << 20));
        let errors = thread::spawn(move || read(stderr, 1 << 20));
        let start = Instant::now();
        let status = loop {
            if cancel.is_cancelled() {
                break Err("cancelled".to_owned());
            }
            if start.elapsed() >= Duration::from_millis(m.timeout_ms) {
                break Err(format!("timed out after {} ms", m.timeout_ms));
            }
            // Keep the leader unreaped until the pipes close so its group
            // number cannot be reused while a descendant is still writing.
            if writer.is_finished() && output.is_finished() && errors.is_finished() {
                match child.try_wait() {
                    Ok(Some(status)) => break Ok(status),
                    Ok(None) => (),
                    Err(e) => break Err(e.to_string()),
                }
            }
            thread::sleep(Duration::from_millis(3));
        };
        if status.is_err() {
            // SAFETY: the unreaped child leads the private group we created.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            let _ = child.wait();
        }
        let stderr = errors.join().unwrap().map_err(|e| problem(e.to_string()))?;
        let stderr = String::from_utf8_lossy(&stderr);
        let fail = |why: String| match stderr.lines().rev().find(|s| !s.trim().is_empty()) {
            Some(line) => problem(format!("{why} — {line}")),
            None => problem(why),
        };
        let status = status.map_err(&fail)?;
        let bytes = output.join().unwrap().map_err(|e| fail(e.to_string()))?;
        let mut answers = Vec::new();
        let mut done = false;
        for line in bytes.split_inclusive(|b| *b == 10) {
            if done {
                return Err(fail("output after done".into()));
            }
            let answer: Answer = serde_json::from_slice(line)
                .map_err(|e| fail(format!("invalid JSON answer: {e}")))?;
            match answer {
                Answer::Failed(mut error) => {
                    error.title = format!("{}: {}", m.name, error.title);
                    if let Some(last) = stderr.lines().last() {
                        error = error.clone().because(format!(
                            "{} {last}",
                            error.cause.as_deref().unwrap_or_default()
                        ));
                    }
                    return Err(error);
                }
                Answer::Done => done = true,
                other => answers.push(other),
            }
        }
        if !status.success() {
            return Err(fail(status.to_string()));
        }
        writer.join().unwrap().map_err(|e| fail(e.to_string()))?;
        Ok(answers)
    }
}
