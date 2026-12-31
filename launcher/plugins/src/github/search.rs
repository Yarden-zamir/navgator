//! Search all of GitHub for what the lists do not have.

use super::{
    api::{Api, Fault},
    lists::{self, Options},
    repo::{Me, Repo, FIELDS},
    said::Said,
};
use navgator_core::{
    plugin::{Batch, Out},
    query::{Key, Op, Query, Test},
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
            Test::Says { key: Key::Above, values, .. } => owners.extend(values.iter().cloned()),
            Test::Says { key: Key::Fact(fact), op: Op::Is, values } if fact == "lang" => {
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

pub fn search(api: &Api, options: &Options, text: &str, out: &Out<Batch>) -> Result<(), Fault> {
    let Some((words, owners)) = words(&Query::parse(text)) else {
        return Ok(());
    };
    let me = lists::me(api, HOUR, &out.cancel)?;
    // Someone who names an owner does not want the rest.
    let everywhere = owners.is_empty();
    let near = if everywhere { places(&me, options) } else { owners };
    let near = near.iter().map(|owner| format!(" user:{owner}"));
    let near = format!("{words}{}", near.collect::<String>());
    let ask = |words: &str| {
        let query = format!("{QUERY} {FIELDS}");
        let variables = json!({ "words": words });
        let title = "The search on GitHub failed";
        let found = api.about(title, &out.cancel).graph(&query, variables, "/found")?;
        let mut repos = found["nodes"].list().iter().filter_map(Repo::read).collect::<Vec<_>>();
        repos.retain(|repo| !options.skips(&repo.owner));
        out.put(Batch::Put(lists::found(&me, &repos)));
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
    use super::super::tape::{node, reply, variables, viewer, Room};
    use navgator_core::{
        item::Tier,
        memory::hear,
        plugin::{Batch, Cancel, Plugin, Scan},
    };
    use serde_json::json;
    use std::collections::BTreeSet;

    /// Searches, and gives the repos of each batch and the words that GitHub got.
    fn search(text: &str) -> (Vec<(String, Tier)>, BTreeSet<String>) {
        let room = Room::new();
        room.on("graphql", |call| {
            let answer = match variables(call)["words"].as_str() {
                None => viewer(),
                Some(words) => {
                    let mut nodes = vec![node("ferry/tide-gate 2020-01-01")];
                    if !words.contains("user:") {
                        nodes.extend(
                            ["dull/tide", "lantern/tidepool"]
                                .map(|name| node(&format!("{name} 2026-12-01"))),
                        );
                    }
                    json!({"data": {"found": {"nodes": nodes}}})
                }
            };
            reply(200, &answer.to_string())
        });
        let scan = Scan { options: json!({"skip": ["Dull"]}), ..Scan::default() };
        let heard = hear(&Cancel::default(), |sink| room.github.search(&scan, text, sink));
        assert_eq!(heard.end(), &Ok(()));
        let found = heard.items.into_iter().flat_map(|batch| match batch {
            Batch::Put(items) => items,
            other => panic!("only items: {other:?}"),
        });
        let repos = found.filter(|item| item.kind == "repo");
        let mut repos = repos.map(|item| (item.id.to_string(), item.tier)).collect::<Vec<_>>();
        repos.sort();
        let calls = room.calls();
        let words = calls.iter().filter_map(|call| variables(call)["words"].as_str());
        (repos, words.map(str::to_string).collect())
    }

    #[test]
    fn a_search_finds_old_repos_of_the_user_and_those_of_others() {
        let (repos, asked) = search("tide lang:rust is:dirty");
        let gate = ("github:ferry/tide-gate".to_string(), Tier::Ours);
        let far = ("github:lantern/tidepool".to_string(), Tier::Others);
        assert_eq!(repos, [gate.clone(), gate, far], "each search shows on its own");
        let all = "tide language:\"rust\" in:name,description fork:true";
        assert_eq!(asked, [all.to_string(), format!("{all} user:Ada user:Ferry")].into());
    }

    #[test]
    fn an_owner_narrows_the_search_and_a_letter_starts_none() {
        for text in ["", "t", "is:dirty", "!tide", "@\"a b\""] {
            assert_eq!(search(text), Default::default(), "{text}");
        }
        let (_, asked) = search("@lantern \"tide pool\"");
        let words = "\"tide pool\" in:name,description fork:true user:lantern";
        assert_eq!(asked, [words.to_string()].into());
    }
}
