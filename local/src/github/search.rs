//! Search all of GitHub for what the lists do not have.

use super::{
    api::{Api, Fault},
    lists::{self, Options},
    repo::{Me, Repo, FIELDS},
};
use navgator_core::{
    item::Item,
    plugin::{Batch, Sink},
    problem::Problem,
    query::{Op, Query, Test},
};
use serde_json::{json, Value};
use std::{collections::BTreeMap, thread};

const QUERY: &str = "query($words:String!){\
    found:search(type:REPOSITORY,first:20,query:$words){nodes{...R}}}";
/// One letter finds everything and nothing.
const SHORTEST: usize = 2;
/// The user is who they were an hour ago.
const HOUR: i64 = 3_600;

/// The same question in the language of GitHub, without the accounts.
fn words(query: &Query) -> Option<(String, Vec<String>)> {
    let mut words = Vec::new();
    let mut owners = Vec::new();
    let mut letters = 0;
    for term in query.terms.iter().filter(|term| !term.not) {
        match &term.test {
            Test::Text { text, exact } => {
                letters += text.chars().count();
                words.push(match exact {
                    true => format!("\"{text}\""),
                    false => text.clone(),
                });
            }
            Test::Below(owner) => owners.push(owner.clone()),
            Test::Fact {
                key,
                op: Op::Is,
                values,
            } if key == "lang" => {
                words.extend(values.iter().map(|lang| format!("language:\"{lang}\"")));
            }
            // The list itself applies the rest.
            _ => {}
        }
    }
    let account = |owner: &String| {
        owner
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
    };
    owners.retain(account);
    (letters >= SHORTEST || !owners.is_empty()).then(|| {
        words.push("in:name,description fork:true".to_string());
        (words.join(" "), owners)
    })
}

pub fn search(api: &Api, options: &Options, text: &str, sink: &Sink<Batch>) -> Result<(), Problem> {
    let Some((words, owners)) = words(&Query::parse(text)) else {
        return Ok(());
    };
    let me = match lists::me(api, HOUR, &sink.cancel) {
        Ok(me) => me,
        Err(fault) => return fault.end(),
    };
    // GitHub needs seconds for a search. Two at a time are quicker than both in
    // one question, and the places of the user are the quicker half.
    let near = if owners.is_empty() {
        places(&me, options)
    } else {
        owners.clone()
    };
    let near = near.iter().map(|owner| format!(" user:{owner}"));
    let near = format!("{words}{}", near.collect::<String>());
    let ask = |words: &str| {
        let query = format!("{QUERY} {FIELDS}");
        let variables = json!({ "words": words });
        let title = "The search on GitHub failed";
        let (data, fault) = api.graph(title, &query, variables, &sink.cancel)?;
        match (&data["found"], fault) {
            (Value::Null, Some(fault)) => Err(fault),
            (found, _) => {
                sink.put(Batch::Put(items(&me, options, found)));
                Ok(())
            }
        }
    };
    let (near, all) = thread::scope(|scope| {
        // Someone who names an owner does not want the rest.
        let all = owners.is_empty().then(|| scope.spawn(|| ask(&words)));
        let near = ask(&near);
        let all = all.map(|all| all.join().expect("the question does not panic"));
        (near, all.unwrap_or(Ok(())))
    });
    near.and(all).or_else(Fault::end)
}

fn places(me: &Me, options: &Options) -> Vec<String> {
    let organizations = me.organizations.iter().map(|owner| &owner.login);
    let mut all = vec![me.login.clone()];
    all.extend(organizations.chain(&options.owners).cloned());
    all.retain(|owner| !options.skips(owner));
    all
}

fn items(me: &Me, options: &Options, found: &Value) -> Vec<Item> {
    let mut items = BTreeMap::new();
    let nodes = found["nodes"].as_array().into_iter().flatten();
    for repo in nodes.filter_map(Repo::read) {
        if !options.skips(&repo.owner) {
            let owner = repo.owner_item(me);
            items.insert(owner.id.clone(), owner);
            items.insert(repo.id(), repo.item(me, &Default::default()));
        }
    }
    items.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::super::{
        repo::tests::node,
        tape::{desk, hear, reply, Tape},
    };
    use super::*;
    use navgator_core::{item::Tier, plugin::Cancel};

    fn tape() -> Tape {
        let tape = Tape::default();
        tape.on("graphql", |call| {
            let body = call.body.as_ref().expect("a question");
            if body["query"].as_str().is_some_and(|query| query.starts_with("{viewer")) {
                return reply(
                    200,
                    r#"{"data":{"viewer":{"login":"ada","organizations":{"nodes":[{"login":"ferry"},{"login":"dull"}]}}}}"#,
                );
            }
            let near = node("ferry", "tide-gate", "2020-01-01T00:00:00Z");
            let far = node("lantern", "tidepool", "2026-12-01T00:00:00Z");
            let words = body["variables"]["words"].as_str().expect("words");
            let nodes = match words.contains("user:") {
                true => vec![near],
                false => vec![near, far],
            };
            let answer = json!({"data": {"found": {"nodes": nodes}}});
            reply(200, &answer.to_string())
        });
        tape
    }

    #[test]
    fn a_search_finds_old_repos_of_the_user_and_those_of_others() {
        let tape = tape();
        let (api, _) = desk(&tape);
        let options = Options {
            skip: vec!["Dull".to_string()],
            ..Options::default()
        };
        let cancel = Cancel::default();
        let heard = hear(&cancel, |sink| {
            sink.done(search(&api, &options, "tide lang:rust is:dirty", &sink));
        });
        assert_eq!(heard.end(), &Ok(()));
        let mut items = BTreeMap::new();
        assert_eq!(heard.items.len(), 2, "each search shows on its own");
        for batch in heard.items {
            let Batch::Put(found) = batch else {
                panic!("only items");
            };
            items.extend(found.into_iter().map(|item| (item.id.clone(), item)));
        }
        let repos = items.values().filter(|item| item.kind == "repo");
        let repos = repos.map(|item| (item.id.as_str(), item.tier));
        assert_eq!(
            repos.collect::<Vec<_>>(),
            [
                ("github:ferry/tide-gate", Tier::Ours),
                ("github:lantern/tidepool", Tier::Others)
            ]
        );
        let mut asked = asked(&tape);
        asked.sort();
        let all = "tide language:\"rust\" in:name,description fork:true";
        assert_eq!(
            asked,
            [all.to_string(), format!("{all} user:ada user:ferry")]
        );
    }

    /// The words of each search.
    fn asked(tape: &Tape) -> Vec<String> {
        let calls = tape.calls().into_iter();
        let words = calls.filter_map(|call| {
            let words = &call.body?["variables"]["words"];
            words.as_str().map(str::to_string)
        });
        words.collect()
    }

    #[test]
    fn an_owner_narrows_the_search_and_a_letter_starts_none() {
        let tape = tape();
        let (api, _) = desk(&tape);
        let ask = |text: &str| {
            let heard = hear(&Cancel::default(), |sink| {
                sink.done(search(&api, &Options::default(), text, &sink));
            });
            assert_eq!(heard.end(), &Ok(()));
        };
        for text in ["", "t", "is:dirty", "!tide", "@\"a b\""] {
            ask(text);
        }
        assert!(tape.calls().is_empty());
        ask("@lantern \"tide pool\"");
        assert_eq!(
            asked(&tape),
            ["\"tide pool\" in:name,description fork:true user:lantern"]
        );
    }
}
