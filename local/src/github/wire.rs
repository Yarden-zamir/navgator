//! One request to GitHub through `gh`, which knows the login and the proxy.

use crate::run::{End, Task};
use navgator_core::plugin::Cancel;
use serde_json::Value;
use std::{process::Command, time::Duration};

const LIMIT: Duration = Duration::from_secs(40);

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
    program: String,
    limit: Duration,
}

impl Gh {
    /// A name without a folder is looked for where programs usually are.
    pub fn new(program: Option<&str>) -> Self {
        Self { program: program.unwrap_or("gh").to_string(), limit: LIMIT }
    }
}

impl Wire for Gh {
    fn send(&self, call: &Call, cancel: &Cancel) -> Result<Reply, Broken> {
        let mut command = Command::new(&self.program);
        command
            .args(["api", "--include", "--method", call.method, &call.path])
            .envs([("GH_PROMPT_DISABLED", "1"), ("GH_NO_UPDATE_NOTIFIER", "1"), ("NO_COLOR", "1")])
            // These print headers or colors into the answer.
            .env_remove("GH_DEBUG")
            .env_remove("GH_FORCE_TTY")
            .env_remove("CLICOLOR_FORCE")
            // A repo in the current folder must not matter.
            .current_dir("/");
        for (name, value) in [("If-None-Match", call.etag.as_deref()), ("Accept", call.accept)] {
            if let Some(value) = value {
                command.args(["--header", &format!("{name}: {value}")]);
            }
        }
        if call.body.is_some() {
            command.args(["--input", "-"]);
        }
        let body = call.body.as_ref().map(Value::to_string);
        let task = Task {
            command,
            limit: self.limit,
            cancel: Some(cancel),
            say: &|_| {},
            enough: &|_| false,
            behind: false,
            input: body.unwrap_or_default().into_bytes(),
        };
        // An answer such as 304 or 404 is a failure for `gh`.
        let (code, out, said) = match task.run() {
            Ok(out) => (Some(0), out, Vec::new()),
            Err(End::Bad { status, out, said }) => (status.code(), out, said),
            Err(End::Missing) => return Err(Broken::NoProgram(self.program.clone())),
            Err(End::NotStarted(error)) => return Err(Broken::Network(error.to_string())),
            Err(End::Cancelled) => return Err(Broken::Cancelled),
            Err(End::Slow) => return Err(Broken::TooSlow),
        };
        let message = said.join("\n");
        let signed_out = code == Some(4) || message.contains("gh auth login");
        parse(&out).ok_or(match signed_out {
            true => Broken::SignedOut,
            false => Broken::Network(message),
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
    use serde_json::json;
    use std::{fs, os::unix::fs::PermissionsExt};

    fn send(script: &str, limit: Duration, cancel: &Cancel) -> Result<Reply, Broken> {
        let folder = tempfile::tempdir().expect("a folder");
        let program = folder.path().join("gh");
        fs::write(&program, format!("#!/bin/sh\n{script}\n")).expect("writable");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("ours");
        let call = Call {
            method: "POST",
            path: "graphql".to_string(),
            etag: Some("7".to_string()),
            body: Some(json!({ "query": "tide" })),
            ..Call::default()
        };
        Gh { limit, ..Gh::new(program.to_str()) }.send(&call, cancel)
    }

    #[test]
    fn the_answer_has_a_status_headers_and_a_body() {
        // The code of `gh` is not 0 for 304, yet there is an answer.
        let script =
            r#"printf 'HTTP/2.0 304 Not Modified\r\nEtag: 7\r\n\r\n'; echo "$@"; cat; exit 1"#;
        let reply = send(script, LIMIT, &Cancel::default()).expect("an answer");
        assert_eq!((reply.status, reply.head("etag")), (304, Some("7")));
        let body = String::from_utf8(reply.body).expect("text");
        for part in ["--method POST graphql", "If-None-Match: 7", r#"{"query":"tide"}"#] {
            assert!(body.contains(part), "{body}");
        }
    }

    #[test]
    fn each_way_to_have_no_answer_is_told_apart() {
        let stopped = Cancel::default();
        stopped.cancel();
        let (long, short) = (LIMIT, Duration::from_millis(50));
        let offline = Broken::Network("no such host".to_string());
        for (script, limit, cancel, broken) in [
            ("echo 'run:  gh auth login' >&2; exit 1", long, Cancel::default(), Broken::SignedOut),
            ("exit 4", long, Cancel::default(), Broken::SignedOut),
            ("echo 'no such host' >&2; exit 1", long, Cancel::default(), offline),
            ("exec sleep 20", short, Cancel::default(), Broken::TooSlow),
            ("exec sleep 20", long, stopped, Broken::Cancelled),
        ] {
            assert_eq!(send(script, limit, &cancel), Err(broken), "{script}");
        }
        let nowhere = Gh::new(Some("/nowhere/gh")).send(&Call::default(), &Cancel::default());
        assert_eq!(nowhere, Err(Broken::NoProgram("/nowhere/gh".to_string())));
    }
}
