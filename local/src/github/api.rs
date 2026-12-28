//! Questions to GitHub, the answers that we keep, and what went wrong.

use super::{
    said::Said,
    twin::Twin,
    wire::{Broken, Call, Reply, Wire},
};
use navgator_core::{
    plugin::{Action, Cancel},
    problem::Problem,
    sync::{Held, Shared},
    world::{Place, World},
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex, RwLock},
};

/// An answer this young is not asked for again.
pub const YOUNG: i64 = 60;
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
    /// The end of a call: a cancel is no problem.
    pub fn end(self) -> Result<(), Problem> {
        match self.why {
            Why::Cancelled => Ok(()),
            _ => Err(self.problem),
        }
    }

    fn fix(self, action: Action) -> Self {
        Self { problem: self.problem.fix(action), ..self }
    }

    fn try_again(self) -> Self {
        Self { problem: self.problem.try_again(), ..self }
    }
}

impl From<Problem> for Fault {
    fn from(problem: Problem) -> Self {
        Self { why: Why::Other, problem }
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

impl<T> Kept<T> {
    pub fn new(at: i64, body: T) -> Self {
        Self { at, etag: None, body }
    }
}

pub struct Api {
    wire: RwLock<Arc<dyn Wire>>,
    world: Arc<dyn World>,
    /// Until when GitHub wants no requests, for each of its limits.
    closed: Mutex<HashMap<&'static str, i64>>,
}

impl Api {
    pub fn new(wire: Arc<dyn Wire>, world: Arc<dyn World>) -> Self {
        Self { wire: RwLock::new(wire), world, closed: Mutex::default() }
    }

    pub fn use_wire(&self, wire: Arc<dyn Wire>) {
        *self.wire.changed() = wire;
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

    /// The same, when it is not older than `limit` seconds.
    pub fn young<T: DeserializeOwned>(&self, name: &str, limit: i64) -> Option<T> {
        let kept = self.kept(name).filter(|kept| self.is_young(kept.at, limit))?;
        Some(kept.body)
    }

    pub fn is_young(&self, at: i64, limit: i64) -> bool {
        // A clock that went back must not keep an answer for ever.
        (0..limit).contains(&(self.now() - at))
    }

    pub fn keep<T: Serialize>(&self, name: &str, kept: &Kept<T>) {
        let text = serde_json::to_string(kept).expect("our own types are JSON");
        // Without it the next look is slower. The host reports a full disk
        // when it saves the list.
        let _ = self.world.write(Place::Cache, &file(name), &text);
    }

    /// `title` says what did not happen when GitHub gives no answer.
    pub fn about<'a>(&'a self, title: &'a str, cancel: &'a Cancel) -> Question<'a> {
        Question { api: self, title, cancel }
    }

    fn closed_until(&self, call: &Call) -> Option<i64> {
        let until = self.closed.held().get(limit_of(call)).copied();
        until.filter(|until| *until > self.now())
    }
}

/// One question, by one of its functions.
pub struct Question<'a> {
    api: &'a Api,
    title: &'a str,
    cancel: &'a Cancel,
}

impl Question<'_> {
    /// Ask GraphQL. `thing` is the place of the part that has to be in the
    /// answer, such as `/repository`. GitHub can refuse something in it; then the
    /// rest counts.
    pub fn graph(&self, query: &str, variables: Value, thing: &str) -> Result<Value, Fault> {
        let call = Call {
            method: "POST",
            path: "graphql".to_string(),
            body: Some(json!({ "query": query, "variables": variables })),
            ..Call::default()
        };
        let reply = self.send(&call)?;
        let mut answer = self.json(&reply)?;
        // Also beside an answer, it can say that GitHub takes no more.
        let fault = answer["errors"].get(0).map(|error| self.graph_fault(error, &call, &reply));
        let data = &mut answer["data"];
        let nothing = match data {
            Value::Null => (Why::Other, "GitHub sent an empty answer"),
            _ => (Why::Missing, "GitHub does not know this account"),
        };
        match data.pointer_mut(thing).map(Value::take) {
            None | Some(Value::Null) => {
                Err(fault.unwrap_or_else(|| self.fault(nothing.0, nothing.1)))
            }
            Some(thing) => Ok(thing),
        }
    }

    /// Get `path`. What did not change since the last time costs nothing.
    pub fn get(&self, path: &str) -> Result<Value, Fault> {
        let now = self.api.now();
        let kept = self.api.kept::<Value>(path);
        let etag = kept.as_ref().and_then(|kept| kept.etag.clone());
        let call = Call { method: "GET", path: path.to_string(), etag, ..Call::default() };
        let kept = match (self.send(&call), kept) {
            (Ok(Reply { status: 304, .. }), Some(kept)) => Kept { at: now, ..kept },
            (Ok(reply), _) => {
                let etag = reply.head("etag").map(str::to_string);
                Kept { at: now, etag, body: self.json(&reply)? }
            }
            (Err(fault), _) if self.api.closed_until(&call).is_some() => {
                Kept::new(now, self.twin(path, fault)?)
            }
            (Err(fault), _) => return Err(fault),
        };
        self.api.keep(path, &kept);
        Ok(kept.body)
    }

    /// The same from the other side, which has a limit of its own. `fault` is why
    /// REST gave no answer, and counts when this gives none either.
    fn twin(&self, path: &str, fault: Fault) -> Result<Value, Fault> {
        let twin = Twin::of(path).filter(|_| fault.why == Why::Later);
        let Some(twin) = twin else { return Err(fault) };
        match self.graph(&twin.query, twin.variables, "/repository") {
            Err(other) if other.why == Why::Later => Err(fault),
            answer => {
                (twin.read)(answer?).ok_or_else(|| self.fault(Why::Missing, "It is not there"))
            }
        }
    }

    /// The bytes of a file in a repo.
    pub fn bytes(&self, path: &str) -> Result<Vec<u8>, Fault> {
        let accept = Some("application/vnd.github.raw");
        let call = Call { method: "GET", path: path.to_string(), accept, ..Call::default() };
        self.send(&call).map(|reply| reply.body)
    }

    /// Change something on GitHub.
    pub fn change(
        &self,
        method: &'static str,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, Fault> {
        let call = Call { method, path: path.to_string(), body, ..Call::default() };
        let reply = self.send(&call)?;
        match reply.status {
            204 => Ok(Value::Null),
            _ => self.json(&reply),
        }
    }

    /// Each reply that is no refusal.
    fn send(&self, call: &Call) -> Result<Reply, Fault> {
        if self.cancel.is_cancelled() {
            return Err(self.lost(Broken::Cancelled));
        }
        if let Some(until) = self.api.closed_until(call) {
            return Err(self.wait(until));
        }
        let wire = Arc::clone(&self.api.wire.seen());
        let reply = wire.send(call, self.cancel).map_err(|broken| self.lost(broken))?;
        match reply.status {
            200..300 | 304 => Ok(reply),
            _ => Err(self.refused(call, &reply)),
        }
    }

    fn json(&self, reply: &Reply) -> Result<Value, Fault> {
        serde_json::from_slice(&reply.body).map_err(|error| {
            let cause = format!("The answer of GitHub makes no sense: {error}");
            self.fault(Why::Other, cause).try_again()
        })
    }

    // ------------------------------------------------------------ problems

    fn fault(&self, why: Why, cause: impl fmt::Display) -> Fault {
        Fault { why, problem: Problem::new(self.title).because(cause) }
    }

    fn signed_out(&self) -> Fault {
        let fix = fix("sign-in", "Sign in", "\u{f408}");
        self.fault(Why::Other, "The GitHub CLI is signed out").fix(fix)
    }

    fn single_sign_on(&self, reply: &Reply) -> Fault {
        let url = reply.head("x-github-sso").and_then(|head| head.split_once("url="));
        let fix = match url {
            Some((_, url)) => open("Sign in to the organization", url.trim()),
            None => fix("sign-in", "Sign in again", "\u{f408}"),
        };
        self.fault(Why::Other, "The organization asks for its single sign-on").fix(fix)
    }

    fn wait(&self, until: i64) -> Fault {
        let minutes = (until - self.api.now() + 59) / 60;
        let unit = if minutes == 1 { "minute" } else { "minutes" };
        let cause = format!("GitHub takes no more requests for {minutes} {unit}");
        self.fault(Why::Later, cause).try_again()
    }

    fn limited(&self, call: &Call, reply: &Reply) -> Fault {
        let number = |name| reply.head(name).and_then(|text| text.parse::<i64>().ok());
        let reset = number("x-ratelimit-reset");
        let reset = reset.filter(|_| number("x-ratelimit-remaining") == Some(0));
        let after = |seconds| self.api.now() + seconds;
        let until = number("retry-after").map(after).or(reset).unwrap_or(after(WAIT));
        self.api.closed.held().insert(limit_of(call), until);
        self.wait(until)
    }

    /// There is no reply at all.
    fn lost(&self, broken: Broken) -> Fault {
        match broken {
            Broken::Cancelled => self.fault(Why::Cancelled, ""),
            Broken::TooSlow => {
                self.fault(Why::TooSlow, "GitHub did not answer in time").try_again()
            }
            Broken::SignedOut => self.signed_out(),
            Broken::NoProgram(name) => self
                .fault(Why::Other, format!("The GitHub CLI is not installed ({name})"))
                .fix(fix("install", "Install it with Homebrew", "\u{f409}"))
                .fix(open("How to install it", "https://cli.github.com")),
            Broken::Network(message) => {
                self.fault(Why::Later, format!("No connection to GitHub: {message}")).try_again()
            }
        }
    }

    fn refused(&self, call: &Call, reply: &Reply) -> Fault {
        let answer = serde_json::from_slice::<Value>(&reply.body).unwrap_or_default();
        let details = answer["errors"].list().iter();
        let details = details.map(|error| error["message"].text().or(error.text()));
        let message = std::iter::once(answer["message"].text()).chain(details).flatten();
        let message = message.collect::<Vec<_>>().join(": ");
        let no_more = reply.head("x-ratelimit-remaining") == Some("0")
            || reply.head("retry-after").is_some()
            || message.to_lowercase().contains("rate limit");
        match reply.status {
            401 => self.signed_out(),
            403 | 429 if no_more => self.limited(call, reply),
            403 if reply.head("x-github-sso").is_some() => self.single_sign_on(reply),
            404 => self.fault(Why::Missing, "It is not there, or this account may not see it"),
            status @ 500.. => self
                .fault(Why::TooSlow, format!("GitHub has trouble ({status})"))
                .try_again()
                .fix(open("GitHub status", "https://www.githubstatus.com")),
            status if message.is_empty() => {
                self.fault(Why::Other, format!("GitHub said no ({status})"))
            }
            // The checks of a branch that was never pushed.
            _ if message.contains("No commit found") => self.fault(Why::Missing, message),
            _ => self.fault(Why::Other, message),
        }
    }

    fn graph_fault(&self, error: &Value, call: &Call, reply: &Reply) -> Fault {
        let message = error["message"].text().unwrap_or("GitHub said no");
        match error["type"].text().unwrap_or_default() {
            "RATE_LIMITED" | "RATE_LIMIT" => self.limited(call, reply),
            "NOT_FOUND" => self.fault(Why::Missing, message),
            "INSUFFICIENT_SCOPES" => self
                .fault(Why::Other, "The login of the GitHub CLI has too few rights")
                .fix(fix("scopes", "Ask for the rights", "\u{f408}")),
            _ if message.contains("SAML") => self.single_sign_on(reply),
            _ if message.starts_with("Something went wrong") => {
                self.fault(Why::TooSlow, message).try_again()
            }
            _ => self.fault(Why::Other, message),
        }
    }
}

/// GitHub counts these apart.
fn limit_of(call: &Call) -> &'static str {
    match call.path.as_str() {
        "graphql" => "graphql",
        _ => "core",
    }
}

/// An action of this plugin that repairs something.
fn fix(id: &str, label: &str, icon: &str) -> Action {
    Action::new(id, label, icon).of(super::ID)
}

fn open(label: &str, url: &str) -> Action {
    fix("open-url", label, "\u{f46c}").value("url", url)
}

/// A safe file name. Different texts get different names.
fn file(name: &str) -> String {
    let safe = |ch: char| if ch.is_ascii_alphanumeric() { ch } else { '-' };
    let short = name.chars().take(60).map(safe).collect::<String>();
    format!("github/{short}-{:016x}.json", hash(name))
}

/// The same in each version, for the names of files in the cache.
pub fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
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
        let ask = || api.about("No page", &Cancel::default()).get("repos/acorn/tidepool");
        let first = ask().expect("an answer");
        let is_young = || api.young::<Value>("repos/acorn/tidepool", YOUNG).is_some();
        assert!(is_young());
        desk.wait(YOUNG);
        assert!(!is_young());
        assert_eq!(ask().expect("the kept answer"), first);
        assert_eq!(tape.calls().len(), 2);
        assert_eq!(tape.calls()[1].etag.as_deref(), Some("\"1\""));
        assert!(is_young());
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
        let ask = || api.about("No list", &Cancel::default()).graph("{x}", Value::Null, "/x");
        let fault = ask().expect_err("limited");
        assert_eq!(cause(&fault), "GitHub takes no more requests for 10 minutes");
        assert!(fault.problem.again);
        ask().expect_err("still limited");
        assert_eq!(tape.calls().len(), 1);
        let other = api.about("x", &Cancel::default()).get("user");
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
            let fault = api.about("No page", &Cancel::default()).get("x").expect_err("no");
            assert_eq!(fault.problem.title, "No page");
            assert!(cause(&fault).contains(reason), "{fault:?}");
            let fixes = &fault.problem.fixes;
            assert_eq!(fixes.first().map(|fix| fix.id.as_str()), id);
            assert!(fixes.iter().all(|fix| fix.plugin == "github"));
        }
        let broken =
            [(Broken::NoProgram("gh".to_string()), "install"), (Broken::SignedOut, "sign-in")];
        for (broken, id) in broken {
            tape.break_with(Some(broken));
            let fault = api.about("No page", &Cancel::default()).get("x").expect_err("no");
            assert_eq!(fault.problem.fixes[0].id, id);
        }
    }

    #[test]
    fn half_an_answer_keeps_its_good_half() {
        let tape = Tape::default();
        tape.on("graphql", |_| {
            reply(
                200,
                r#"{"data":{"a":{"b":1,"c":null}},"errors":[{"type":"NOT_FOUND","path":["a","c"],"message":"no c"}]}"#,
            )
        });
        let (api, _) = desk(&tape);
        let half = api.about("No list", &Cancel::default()).graph("{a{b c}}", Value::Null, "/a");
        assert_eq!(half, Ok(json!({"b": 1, "c": null})));
    }
}
