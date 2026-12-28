//! Questions to GitHub, the answers that we keep, and what went wrong.

use super::{
    twin::Twin,
    wire::{Broken, Call, Reply, Wire},
};
use navgator_core::{
    plugin::{Action, Cancel},
    problem::Problem,
    world::{Place, World},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, RwLock},
};

/// An answer this young is not asked for again.
const YOUNG: i64 = 60;
/// How long to wait when GitHub does not say it.
const WAIT: i64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The user moved on. Nobody needs to hear about it.
    Cancelled,
    /// GitHub gave up on a large question. A smaller one can work.
    TooSlow,
    /// There is no such thing, or the user may not see it.
    Missing,
    /// It passes by itself: no connection, or too many requests.
    Later,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub why: Why,
    pub problem: Problem,
}

impl Fault {
    fn new(why: Why, problem: Problem) -> Self {
        Self { why, problem }
    }

    /// The end of a call: a cancel is no problem.
    pub fn end(self) -> Result<(), Problem> {
        match self.why {
            Why::Cancelled => Ok(()),
            _ => Err(self.problem),
        }
    }
}

/// An answer in the cache folder.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept<T> {
    /// When GitHub said it, in Unix seconds.
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    pub body: T,
}

pub struct Api {
    wire: RwLock<Arc<dyn Wire>>,
    pub world: Arc<dyn World>,
    /// Until when GitHub wants no requests, for each of its limits.
    closed: Mutex<HashMap<&'static str, i64>>,
}

impl Api {
    pub fn new(wire: Arc<dyn Wire>, world: Arc<dyn World>) -> Self {
        Self {
            wire: RwLock::new(wire),
            world,
            closed: Mutex::default(),
        }
    }

    pub fn use_wire(&self, wire: Arc<dyn Wire>) {
        *self.wire.write().expect("the lock is fine") = wire;
    }

    pub fn now(&self) -> i64 {
        self.world.now()
    }

    // --------------------------------------------------------------- cache

    /// A cache that cannot be read is no cache.
    pub fn kept<T: DeserializeOwned>(&self, name: &str) -> Option<Kept<T>> {
        let text = self.world.read(Place::Cache, &file(name)).ok()??;
        serde_json::from_str(&text).ok()
    }

    pub fn keep<T: Serialize>(&self, name: &str, kept: &Kept<T>) {
        let text = serde_json::to_string(kept).expect("our own types are JSON");
        // Without it the next look is slower. The host reports a full disk
        // when it saves the list.
        let _ = self.world.write(Place::Cache, &file(name), &text);
    }

    // ----------------------------------------------------------- questions

    /// A GraphQL question. GitHub can answer one half and refuse the other, so
    /// the data comes with what went wrong. `title` says what did not happen.
    pub fn graph(
        &self,
        title: &str,
        query: &str,
        variables: Value,
        cancel: &Cancel,
    ) -> Result<(Value, Option<Fault>), Fault> {
        let call = Call {
            method: "POST",
            path: "graphql".to_string(),
            body: Some(json!({ "query": query, "variables": variables })),
            ..Call::default()
        };
        let reply = self.send(title, &call, cancel)?;
        if reply.status != 200 {
            return Err(self.refused(title, &call, &reply));
        }
        let mut answer = json(title, &reply)?;
        let fault = answer["errors"]
            .as_array()
            .and_then(|errors| errors.first())
            .map(|error| self.graph_fault(title, error, &reply));
        match answer["data"].take() {
            Value::Null => Err(fault.unwrap_or_else(|| {
                Fault::new(
                    Why::Other,
                    Problem::new(title).because("GitHub sent an empty answer"),
                )
            })),
            data => Ok((data, fault)),
        }
    }

    /// The last answer to [`Self::ask`] and whether it is too young to ask again.
    pub fn known(&self, path: &str) -> Option<(Value, bool)> {
        let kept = self.kept::<Value>(path)?;
        Some((kept.body, self.is_young(kept.at, YOUNG)))
    }

    pub fn is_young(&self, at: i64, limit: i64) -> bool {
        // A clock that went back must not keep an answer for ever.
        (0..limit).contains(&(self.now() - at))
    }

    /// Get `path`. What did not change since the last time costs nothing.
    pub fn ask(&self, title: &str, path: &str, cancel: &Cancel) -> Result<Value, Fault> {
        let kept = self.kept::<Value>(path);
        let call = Call {
            method: "GET",
            path: path.to_string(),
            etag: kept.as_ref().and_then(|kept| kept.etag.clone()),
            ..Call::default()
        };
        let answer = self.send(title, &call, cancel).and_then(|reply| {
            match reply.status == 200 || reply.status == 304 && kept.is_some() {
                true => Ok(reply),
                false => Err(self.refused(title, &call, &reply)),
            }
        });
        let reply = match answer {
            Err(fault) if fault.why == Why::Later && self.is_closed(limit_of(&call)) => {
                let twin = Twin::of(path).ok_or(fault.clone())?;
                let body = self.ask_twin(title, &twin, cancel, fault)?;
                let kept = Kept {
                    at: self.now(),
                    etag: None,
                    body,
                };
                self.keep(path, &kept);
                return Ok(kept.body);
            }
            answer => answer?,
        };
        let kept = match (reply.status, kept) {
            (304, Some(kept)) => Kept {
                at: self.now(),
                ..kept
            },
            _ => Kept {
                at: self.now(),
                etag: reply.head("etag").map(str::to_string),
                body: json(title, &reply)?,
            },
        };
        self.keep(path, &kept);
        Ok(kept.body)
    }

    /// The same from the other side, which has a limit of its own. `fault` is why
    /// REST gave no answer, and counts when this gives none either.
    fn ask_twin(
        &self,
        title: &str,
        twin: &Twin,
        cancel: &Cancel,
        fault: Fault,
    ) -> Result<Value, Fault> {
        match self.graph(title, &twin.query, twin.variables.clone(), cancel) {
            Err(other) if other.why == Why::Later => Err(fault),
            Err(other) => Err(other),
            Ok((data, other)) => twin.read(&data).ok_or_else(|| {
                other.unwrap_or_else(|| {
                    let problem = Problem::new(title);
                    Fault::new(Why::Missing, problem.because("It is not there"))
                })
            }),
        }
    }

    fn is_closed(&self, limit: &'static str) -> bool {
        let closed = self.closed.lock().expect("the lock is fine");
        closed.get(limit).is_some_and(|until| *until > self.now())
    }

    /// The bytes of a file in a repo.
    pub fn bytes(&self, title: &str, path: &str, cancel: &Cancel) -> Result<Vec<u8>, Fault> {
        let call = Call {
            method: "GET",
            path: path.to_string(),
            accept: Some("application/vnd.github.raw"),
            ..Call::default()
        };
        let reply = self.send(title, &call, cancel)?;
        match reply.status {
            200 => Ok(reply.body),
            _ => Err(self.refused(title, &call, &reply)),
        }
    }

    /// Change something on GitHub.
    pub fn change(
        &self,
        title: &str,
        method: &'static str,
        path: &str,
        body: Option<Value>,
        cancel: &Cancel,
    ) -> Result<Value, Fault> {
        let call = Call {
            method,
            path: path.to_string(),
            body,
            ..Call::default()
        };
        let reply = self.send(title, &call, cancel)?;
        match reply.status {
            204 => Ok(Value::Null),
            200..300 => json(title, &reply),
            _ => Err(self.refused(title, &call, &reply)),
        }
    }

    fn send(&self, title: &str, call: &Call, cancel: &Cancel) -> Result<Reply, Fault> {
        if cancel.is_cancelled() {
            return Err(Fault::new(Why::Cancelled, Problem::new(title)));
        }
        let until = {
            let closed = self.closed.lock().expect("the lock is fine");
            closed.get(limit_of(call)).copied()
        };
        if let Some(until) = until.filter(|until| *until > self.now()) {
            return Err(self.wait(title, until));
        }
        let wire = Arc::clone(&self.wire.read().expect("the lock is fine"));
        wire.send(call, cancel).map_err(|broken| {
            let problem = Problem::new(title);
            match broken {
                Broken::Cancelled => Fault::new(Why::Cancelled, problem),
                Broken::TooSlow => Fault::new(
                    Why::TooSlow,
                    problem.because("GitHub did not answer in time").try_again(),
                ),
                Broken::SignedOut => Fault::new(Why::Other, signed_out(problem)),
                Broken::NoProgram(name) => Fault::new(
                    Why::Other,
                    problem
                        .because(format!("The GitHub CLI is not installed ({name})"))
                        .fix(fix("install", "Install it with Homebrew", "\u{f409}"))
                        .fix(open("How to install it", "https://cli.github.com")),
                ),
                Broken::Network(message) => Fault::new(
                    Why::Later,
                    problem
                        .because(format!("No connection to GitHub: {message}"))
                        .try_again(),
                ),
            }
        })
    }

    // ------------------------------------------------------------ problems

    fn wait(&self, title: &str, until: i64) -> Fault {
        let minutes = (until - self.now() + 59) / 60;
        let unit = if minutes == 1 { "minute" } else { "minutes" };
        let cause = format!("GitHub takes no more requests for {minutes} {unit}");
        Fault::new(Why::Later, Problem::new(title).because(cause).try_again())
    }

    fn limited(&self, title: &str, call: &Call, reply: &Reply) -> Fault {
        let number = |name| reply.head(name).and_then(|text| text.parse::<i64>().ok());
        let until = match number("retry-after") {
            Some(seconds) => self.now() + seconds,
            None => number("x-ratelimit-reset")
                .filter(|_| number("x-ratelimit-remaining") == Some(0))
                .unwrap_or(self.now() + WAIT),
        };
        let mut closed = self.closed.lock().expect("the lock is fine");
        closed.insert(limit_of(call), until);
        drop(closed);
        self.wait(title, until)
    }

    fn refused(&self, title: &str, call: &Call, reply: &Reply) -> Fault {
        let problem = Problem::new(title);
        let answer = serde_json::from_slice::<Value>(&reply.body).unwrap_or_default();
        let message = answer["message"].as_str().unwrap_or_default();
        let details = answer["errors"].as_array().into_iter().flatten();
        let details = details.filter_map(|error| error["message"].as_str().or(error.as_str()));
        let message = std::iter::once(message)
            .chain(details)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(": ");
        let no_more = reply.head("x-ratelimit-remaining") == Some("0")
            || reply.head("retry-after").is_some()
            || message.to_lowercase().contains("rate limit");
        match reply.status {
            401 => Fault::new(Why::Other, signed_out(problem)),
            403 | 429 if no_more => self.limited(title, call, reply),
            403 if reply.head("x-github-sso").is_some() => {
                Fault::new(Why::Other, single_sign_on(problem, reply))
            }
            404 => Fault::new(
                Why::Missing,
                problem.because("It is not there, or this account may not see it"),
            ),
            500.. => Fault::new(
                Why::TooSlow,
                problem
                    .because(format!("GitHub has trouble ({})", reply.status))
                    .try_again()
                    .fix(open("GitHub status", "https://www.githubstatus.com")),
            ),
            status if message.is_empty() => Fault::new(
                Why::Other,
                problem.because(format!("GitHub said no ({status})")),
            ),
            _ => Fault::new(Why::Other, problem.because(message)),
        }
    }

    fn graph_fault(&self, title: &str, error: &Value, reply: &Reply) -> Fault {
        let problem = Problem::new(title);
        let message = error["message"].as_str().unwrap_or("GitHub said no");
        let graph = Call {
            path: "graphql".to_string(),
            ..Call::default()
        };
        match error["type"].as_str().unwrap_or_default() {
            "RATE_LIMITED" | "RATE_LIMIT" => self.limited(title, &graph, reply),
            "NOT_FOUND" => Fault::new(Why::Missing, problem.because(message)),
            "INSUFFICIENT_SCOPES" => Fault::new(
                Why::Other,
                problem
                    .because("The login of the GitHub CLI has too few rights")
                    .fix(fix("scopes", "Ask for the rights", "\u{f408}")),
            ),
            _ if message.contains("SAML") => Fault::new(Why::Other, single_sign_on(problem, reply)),
            _ if message.starts_with("Something went wrong") => {
                Fault::new(Why::TooSlow, problem.because(message).try_again())
            }
            _ => Fault::new(Why::Other, problem.because(message)),
        }
    }
}

fn json(title: &str, reply: &Reply) -> Result<Value, Fault> {
    serde_json::from_slice(&reply.body).map_err(|error| {
        let cause = format!("The answer of GitHub makes no sense: {error}");
        Fault::new(Why::Other, Problem::new(title).because(cause).try_again())
    })
}

/// GitHub counts these apart.
fn limit_of(call: &Call) -> &'static str {
    if call.path == "graphql" {
        "graphql"
    } else {
        "core"
    }
}

/// An action of this plugin that repairs something.
fn fix(id: &str, label: &str, icon: &str) -> Action {
    Action {
        plugin: super::ID.to_string(),
        ..Action::new(id, label, icon)
    }
}

fn open(label: &str, url: &str) -> Action {
    Action {
        values: [("url".to_string(), url.to_string())].into(),
        ..fix("open-url", label, "\u{f46c}")
    }
}

fn signed_out(problem: Problem) -> Problem {
    problem
        .because("The GitHub CLI is signed out")
        .fix(fix("sign-in", "Sign in", "\u{f408}"))
}

fn single_sign_on(problem: Problem, reply: &Reply) -> Problem {
    let problem = problem.because("The organization asks for its single sign-on");
    let url = reply
        .head("x-github-sso")
        .and_then(|head| head.split_once("url="))
        .map(|(_, url)| url.trim());
    match url {
        Some(url) => problem.fix(open("Sign in to the organization", url)),
        None => problem.fix(fix("sign-in", "Sign in again", "\u{f408}")),
    }
}

/// A safe file name. Different texts get different names.
fn file(name: &str) -> String {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in name.bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    }
    let safe = |ch: char| if ch.is_ascii_alphanumeric() { ch } else { '-' };
    let short = name.chars().take(60).map(safe).collect::<String>();
    format!("github/{short}-{hash:016x}.json")
}

#[cfg(test)]
mod tests {
    use super::super::tape::{desk, reply, Tape};
    use super::*;

    fn cause(fault: &Fault) -> &str {
        fault.problem.cause.as_deref().unwrap_or_default()
    }

    #[test]
    fn an_answer_that_did_not_change_is_not_sent_again() {
        let tape = Tape::default();
        tape.on("repos/acorn/tidepool", |call| match &call.etag {
            None => {
                let mut reply = reply(200, r#"{"name":"tidepool"}"#);
                reply.heads.push(("etag".to_string(), "\"1\"".to_string()));
                reply
            }
            Some(_) => reply(304, ""),
        });
        let (api, desk) = desk(&tape);
        let ask = || api.ask("No page", "repos/acorn/tidepool", &Cancel::default());
        let first = ask().expect("an answer");
        assert!(api.known("repos/acorn/tidepool").expect("kept").1);
        desk.wait(YOUNG);
        assert!(!api.known("repos/acorn/tidepool").expect("kept").1);
        assert_eq!(ask().expect("the kept answer"), first);
        assert_eq!(tape.calls().len(), 2);
        assert_eq!(tape.calls()[1].etag.as_deref(), Some("\"1\""));
        assert!(api.known("repos/acorn/tidepool").expect("kept").1);
    }

    #[test]
    fn after_the_limit_nothing_is_asked_until_it_ends() {
        let tape = Tape::default();
        let until = desk(&tape).0.now() + 600;
        tape.on("graphql", move |_| {
            let mut reply = reply(
                200,
                r#"{"errors":[{"type":"RATE_LIMITED","message":"API rate limit exceeded"}]}"#,
            );
            reply.heads = vec![
                ("x-ratelimit-remaining".to_string(), "0".to_string()),
                ("x-ratelimit-reset".to_string(), until.to_string()),
            ];
            reply
        });
        tape.on("user", |_| reply(200, "{}"));
        let (api, desk) = desk(&tape);
        let ask = || api.graph("No list", "{x}", Value::Null, &Cancel::default());
        let fault = ask().expect_err("limited");
        assert_eq!(
            cause(&fault),
            "GitHub takes no more requests for 10 minutes"
        );
        assert!(fault.problem.again);
        ask().expect_err("still limited");
        assert_eq!(tape.calls().len(), 1);
        let other = api.ask("x", "user", &Cancel::default());
        assert!(other.is_ok(), "the other limit is open");
        desk.wait(601);
        ask().expect_err("asked again");
        assert_eq!(tape.calls().len(), 3);
    }

    #[test]
    fn each_refusal_has_its_reason_and_a_way_out() {
        let tape = Tape::default();
        let (api, _) = desk(&tape);
        let mut sso = reply(403, r#"{"message":"Resource protected by SAML"}"#);
        sso.heads.push((
            "x-github-sso".to_string(),
            "required; url=https://github.com/orgs/ferry/sso?x=1".to_string(),
        ));
        let taken = r#"{"message":"Repository creation failed.","errors":[{"message":"name already exists on this account"}]}"#;
        let cases = [
            (reply(401, "{}"), "signed out", Some("sign-in")),
            (sso, "single sign-on", Some("open-url")),
            (reply(404, "{}"), "not there", None),
            (reply(502, "<html>"), "trouble (502)", Some("open-url")),
            (reply(422, taken), "name already exists", None),
        ];
        for (answer, reason, id) in cases {
            tape.on("x", move |_| answer.clone());
            let fault = api.ask("No page", "x", &Cancel::default()).expect_err("no");
            assert_eq!(fault.problem.title, "No page");
            assert!(cause(&fault).contains(reason), "{fault:?}");
            let fixes = &fault.problem.fixes;
            assert_eq!(fixes.first().map(|fix| fix.id.as_str()), id);
            assert!(fixes.iter().all(|fix| fix.plugin == "github"));
        }
        let broken = [
            (Broken::NoProgram("gh".to_string()), "install"),
            (Broken::SignedOut, "sign-in"),
        ];
        for (broken, id) in broken {
            tape.break_with(Some(broken));
            let fault = api.ask("No page", "x", &Cancel::default()).expect_err("no");
            assert_eq!(fault.problem.fixes[0].id, id);
        }
    }

    #[test]
    fn half_an_answer_keeps_its_good_half() {
        let tape = Tape::default();
        tape.on("graphql", |_| {
            reply(
                200,
                r#"{"data":{"a":1,"b":null},"errors":[{"type":"NOT_FOUND","path":["b"],"message":"no b"}]}"#,
            )
        });
        let (api, _) = desk(&tape);
        let (data, fault) = api
            .graph("No list", "{a b}", Value::Null, &Cancel::default())
            .expect("half");
        assert_eq!(data["a"], 1);
        assert_eq!(fault.map(|fault| fault.why), Some(Why::Missing));
    }
}
