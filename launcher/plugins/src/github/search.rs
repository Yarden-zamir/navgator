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
