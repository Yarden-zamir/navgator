//! Search all of GitHub for what the lists do not have.

use super::{
    api::{Api, Fault},
    lists::{self, Options},
    repo::{Me, Repo, FIELDS},
    said::Said,
};
use navgator_core::{
    plugin::{Batch, Sink},
    query::{Op, Query, Test},
};
use serde_json::json;
use std::thread;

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
            Test::Fact { key, op: Op::Is, values } if key == "lang" => {
                words.extend(values.iter().map(|lang| format!("language:\"{lang}\"")));
            }
            // The list itself applies the rest.
            _ => {}
        }
    }
    let account = |owner: &String| owner.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-');
    owners.retain(account);
    (letters >= SHORTEST || !owners.is_empty()).then(|| {
        words.push("in:name,description fork:true".to_string());
        (words.join(" "), owners)
    })
}

pub fn search(api: &Api, options: &Options, text: &str, sink: &Sink<Batch>) -> Result<(), Fault> {
    let Some((words, owners)) = words(&Query::parse(text)) else {
        return Ok(());
    };
    let me = lists::me(api, HOUR, &sink.cancel)?;
    // Someone who names an owner does not want the rest.
    let everywhere = owners.is_empty();
    let near = if everywhere { places(&me, options) } else { owners };
    let near = near.iter().map(|owner| format!(" user:{owner}"));
    let near = format!("{words}{}", near.collect::<String>());
    let ask = |words: &str| {
        let query = format!("{QUERY} {FIELDS}");
        let variables = json!({ "words": words });
        let title = "The search on GitHub failed";
        let found = api.about(title, &sink.cancel).graph(&query, variables, "/found")?;
        let mut repos = found["nodes"].list().iter().filter_map(Repo::read).collect::<Vec<_>>();
        repos.retain(|repo| !options.skips(&repo.owner));
        sink.put(Batch::Put(lists::found(&me, &repos)));
        Ok(())
    };
    // GitHub needs seconds for a search. Two at a time are quicker than both in
    // one question, and the places of the user are the quicker half.
    thread::scope(|scope| {
        let all = everywhere.then(|| scope.spawn(|| ask(&words)));
        let near = ask(&near);
        near.and(all.map_or(Ok(()), |all| all.join().expect("the question does not panic")))
    })
}

fn places(me: &Me, options: &Options) -> Vec<String> {
    let organizations = me.organizations.iter().map(|owner| &owner.login);
    let all = std::iter::once(&me.login).chain(organizations).chain(&options.owners);
    all.filter(|owner| !options.skips(owner)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::super::{
        repo::tests::node,
        tape::{desk, hear, reply, Tape},
    };
    use super::*;
    use navgator_core::{item::Tier, plugin::Cancel};
    use std::collections::BTreeMap;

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
        let options = Options { skip: vec!["Dull".to_string()], ..Options::default() };
        let cancel = Cancel::default();
        let heard = hear(&cancel, |sink| {
            sink.done(search(&api, &options, "tide lang:rust is:dirty", &sink).or_else(Fault::end));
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
            [("github:ferry/tide-gate", Tier::Ours), ("github:lantern/tidepool", Tier::Others)]
        );
        let mut asked = asked(&tape);
        asked.sort();
        let all = "tide language:\"rust\" in:name,description fork:true";
        assert_eq!(asked, [all.to_string(), format!("{all} user:ada user:ferry")]);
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
                sink.done(search(&api, &Options::default(), text, &sink).or_else(Fault::end));
            });
            assert_eq!(heard.end(), &Ok(()));
        };
        for text in ["", "t", "is:dirty", "!tide", "@\"a b\""] {
            ask(text);
        }
        assert!(tape.calls().is_empty());
        ask("@lantern \"tide pool\"");
        assert_eq!(asked(&tape), ["\"tide pool\" in:name,description fork:true user:lantern"]);
    }
}
