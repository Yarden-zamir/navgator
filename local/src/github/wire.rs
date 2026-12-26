//! One request to GitHub through `gh`, which knows the login and the proxy.

use navgator_core::plugin::Cancel;
use serde_json::Value;
use std::{
    env,
    ffi::OsString,
    io::{ErrorKind, Read, Write},
    path::PathBuf,
    process::{Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

const LIMIT: Duration = Duration::from_secs(40);
const LOOK_AGAIN: Duration = Duration::from_millis(8);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Call {
    pub method: &'static str,
    /// Such as `graphql` or `repos/acorn/tidepool`.
    pub path: String,
    pub etag: Option<String>,
    pub accept: Option<&'static str>,
    pub body: Option<Value>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub status: u16,
    /// Names in lower case.
    pub heads: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn head(&self, name: &str) -> Option<&str> {
        let head = self.heads.iter().find(|(have, _)| have == name);
        head.map(|(_, value)| value.as_str())
    }
}

/// There is no reply at all.
#[derive(Clone, Debug, PartialEq)]
pub enum Broken {
    NoProgram(String),
    SignedOut,
    /// The message of `gh`.
    Network(String),
    TooSlow,
    Cancelled,
}

pub trait Wire: Send + Sync + 'static {
    fn send(&self, call: &Call, cancel: &Cancel) -> Result<Reply, Broken>;
}

/// The program `gh`.
pub struct Gh {
    program: OsString,
    limit: Duration,
}

impl Gh {
    /// Without a name, look where programs usually are: an app that the Dock
    /// started has a short PATH.
    pub fn new(program: Option<&str>) -> Self {
        Self {
            program: program.map_or_else(find, OsString::from),
            limit: LIMIT,
        }
    }
}

fn find() -> OsString {
    let path = env::var_os("PATH").unwrap_or_default();
    let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
    env::split_paths(&path)
        .chain([
            "/opt/homebrew/bin".into(),
            "/usr/local/bin".into(),
            home.join(".local/bin"),
            home.join(".nix-profile/bin"),
        ])
        .map(|folder| folder.join("gh"))
        .find(|program| program.is_file())
        .map_or_else(|| "gh".into(), PathBuf::into_os_string)
}

impl Wire for Gh {
    fn send(&self, call: &Call, cancel: &Cancel) -> Result<Reply, Broken> {
        let mut command = Command::new(&self.program);
        command
            .args(["api", "--include", "--method", call.method, &call.path])
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1")
            // These print headers or colors into the answer.
            .env_remove("GH_DEBUG")
            .env_remove("GH_FORCE_TTY")
            .env_remove("CLICOLOR_FORCE")
            // A repo in the current folder must not matter.
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(etag) = &call.etag {
            command.args(["--header", &format!("If-None-Match: {etag}")]);
        }
        if let Some(accept) = call.accept {
            command.args(["--header", &format!("Accept: {accept}")]);
        }
        if call.body.is_some() {
            command.args(["--input", "-"]);
        }
        let body = call.body.as_ref().map(Value::to_string);
        let Output {
            status,
            stdout,
            stderr,
        } = self.finish(command, body, cancel)?;
        if let Some(reply) = parse(&stdout) {
            return Ok(reply);
        }
        let message = String::from_utf8_lossy(&stderr).trim().to_string();
        if status.code() == Some(4) || message.contains("gh auth login") {
            return Err(Broken::SignedOut);
        }
        Err(Broken::Network(message))
    }
}

impl Gh {
    fn finish(
        &self,
        mut command: Command,
        body: Option<String>,
        cancel: &Cancel,
    ) -> Result<Output, Broken> {
        let mut child = command.spawn().map_err(|error| match error.kind() {
            ErrorKind::NotFound => Broken::NoProgram(self.program.to_string_lossy().into_owned()),
            _ => Broken::Network(error.to_string()),
        })?;
        let started = Instant::now();
        let mut input = child.stdin.take().expect("stdin is a pipe");
        let mut out = child.stdout.take().expect("stdout is a pipe");
        let mut err = child.stderr.take().expect("stderr is a pipe");
        // Threads, so that a full pipe never stops the program.
        thread::spawn(move || {
            if let Some(body) = body {
                // A program that ended early says why itself.
                let _ = input.write_all(body.as_bytes());
            }
        });
        let out = thread::spawn(move || {
            let mut bytes = Vec::new();
            out.read_to_end(&mut bytes).map(|_| bytes)
        });
        let err = thread::spawn(move || {
            let mut bytes = Vec::new();
            err.read_to_end(&mut bytes).map(|_| bytes)
        });
        let status = loop {
            let stop = if cancel.is_cancelled() {
                Some(Broken::Cancelled)
            } else if started.elapsed() > self.limit {
                Some(Broken::TooSlow)
            } else {
                None
            };
            if let Some(stop) = stop {
                // It may have ended by itself in this moment.
                let _ = child.kill();
                let _ = child.wait();
                return Err(stop);
            }
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) => thread::sleep(LOOK_AGAIN),
                Err(error) => return Err(Broken::Network(error.to_string())),
            }
        };
        let read = |thread: thread::JoinHandle<std::io::Result<Vec<u8>>>| {
            thread
                .join()
                .expect("reading does not panic")
                .map_err(|error| Broken::Network(error.to_string()))
        };
        Ok(Output {
            status,
            stdout: read(out)?,
            stderr: read(err)?,
        })
    }
}

/// `HTTP/2.0 200 OK`, the headers, an empty line and the body.
fn parse(out: &[u8]) -> Option<Reply> {
    let end = out.windows(4).position(|bytes| bytes == b"\r\n\r\n")?;
    let text = String::from_utf8_lossy(&out[..end]);
    let mut lines = text.lines();
    let first = lines.next()?.strip_prefix("HTTP/")?;
    Some(Reply {
        status: first.split(' ').nth(1)?.parse().ok()?,
        heads: lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_string()))
            .collect(),
        body: out[end + 4..].to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn fake(script: &str) -> (tempfile::TempDir, Gh) {
        let folder = tempfile::tempdir().expect("a folder");
        let program = folder.path().join("gh");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).expect("writable");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("ours");
        let gh = Gh::new(program.to_str());
        (folder, gh)
    }

    fn call() -> Call {
        Call {
            method: "POST",
            path: "graphql".to_string(),
            etag: Some("\"7\"".to_string()),
            body: Some(serde_json::json!({ "query": "tide" })),
            ..Call::default()
        }
    }

    #[test]
    fn the_answer_has_a_status_headers_and_a_body() {
        // The code of `gh` is not 0 for 304, yet there is an answer.
        let (_folder, gh) = fake(
            r#"printf 'HTTP/2.0 304 Not Modified\r\nEtag: "7"\r\n\r\n'; echo "$@"; cat; exit 1"#,
        );
        let reply = gh.send(&call(), &Cancel::default()).expect("an answer");
        assert_eq!((reply.status, reply.head("etag")), (304, Some("\"7\"")));
        let body = String::from_utf8(reply.body).expect("text");
        assert!(body.contains("--method POST graphql"), "{body}");
        assert!(body.contains("If-None-Match: \"7\""), "{body}");
        assert!(body.ends_with(r#"{"query":"tide"}"#), "{body}");
    }

    #[test]
    fn each_way_to_have_no_answer_is_told_apart() {
        let send = |gh: &Gh| gh.send(&call(), &Cancel::default()).expect_err("broken");
        let none = Gh::new(Some("/nowhere/gh"));
        assert_eq!(send(&none), Broken::NoProgram("/nowhere/gh".to_string()));
        let (_folder, gh) = fake("echo 'please run:  gh auth login' >&2; exit 4");
        assert_eq!(send(&gh), Broken::SignedOut);
        let (_folder, gh) = fake("echo 'no such host' >&2; exit 1");
        assert_eq!(send(&gh), Broken::Network("no such host".to_string()));
        let (_folder, mut gh) = fake("exec sleep 20");
        gh.limit = Duration::from_millis(50);
        assert_eq!(send(&gh), Broken::TooSlow);
    }

    #[test]
    fn a_cancel_stops_the_program() {
        let (_folder, gh) = fake("exec sleep 20");
        let cancel = Cancel::default();
        let later = cancel.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            later.cancel();
        });
        let started = Instant::now();
        assert_eq!(gh.send(&call(), &cancel), Err(Broken::Cancelled));
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
