//! The page of a user or an organization, with its latest repos.

use super::*;
use crate::github::{
    lists,
    repo::{self, Repo, FIELDS},
};

pub fn owner_page(
    api: &Api,
    options: &Options,
    owner: &str,
    sink: &Sink<Doc>,
) -> Result<(), Fault> {
    let query = format!(
        "query($owner:String!){{repositoryOwner(login:$owner){{login \
         ...on User{{name bio followers{{totalCount}}}} ...on Organization{{name description}} \
         repositories(first:15,ownerAffiliations:[OWNER],\
         orderBy:{{field:PUSHED_AT,direction:DESC}}){{totalCount nodes{{...R}}}}}}}} {FIELDS}"
    );
    let listed = lists::known_repos(api, options);
    let doc = |body: &Value| {
        let text = |key: &str| body[key].as_str().filter(|text| !text.is_empty());
        let mut blocks = vec![Block::Title {
            text: text("name").or(text("login")).unwrap_or(owner).to_string(),
        }];
        blocks.extend(text("bio").or(text("description")).map(note));
        let total = body["repositories"]["totalCount"].as_u64().unwrap_or(0);
        let mut facts = vec![fact("\u{f401}", format!("{total} repos"))];
        if let Some(count) = body["followers"]["totalCount"].as_u64() {
            facts.push(fact("\u{f41e}", format!("{count} followers")));
        }
        blocks.push(Block::Facts { facts });
        let nodes = body["repositories"]["nodes"].as_array();
        let repos = nodes.into_iter().flatten().filter_map(Repo::read);
        let rows = repos.map(|repo| {
            let id = repo.id();
            let time = repo.changed().map(|time| time::ago(time, api.now()));
            let url = format!("https://github.com/{}/{}", repo.owner, repo.name);
            Row {
                // What the list does not have can still open its page.
                to: Some(match listed.iter().any(|have| have.id() == id) {
                    true => Link::Item(id),
                    false => Link::Url(url),
                }),
                ..row(
                    "\u{f401}",
                    Tone::Plain,
                    repo.name,
                    join([repo.about.as_deref(), time.as_deref()]),
                    None,
                )
            }
        });
        blocks.push(Block::Rows {
            title: Some("Latest".to_string()),
            rows: rows.collect(),
        });
        Doc { blocks }
    };
    let question = Question {
        title: &format!("No page of {owner}"),
        name: &format!("owner {}", repo::owner_id(owner)),
        query: &query,
        variables: json!({ "owner": owner }),
        root: "repositoryOwner",
    };
    question.show(api, sink, doc)
}
