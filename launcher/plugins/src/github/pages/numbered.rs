//! The open pull requests and issues of a repo.

use super::*;

impl Desk<'_> {
    pub fn pulls(&self, full: &str, branch: Option<&str>) -> Result<(), Fault> {
        let query = format!(
            "query($owner:String!,$name:String!,$branch:String!,$one:Boolean!){{\
             repository(owner:$owner,name:$name){{\
             here:pullRequests(headRefName:$branch,first:20,\
             orderBy:{{field:CREATED_AT,direction:DESC}})@include(if:$one){{nodes{{...P}}}}\
             open:pullRequests(states:OPEN,first:40,\
             orderBy:{{field:UPDATED_AT,direction:DESC}}){{totalCount nodes{{...P}}}}}}}} {}",
            pulls::FIELDS
        );
        let ask = about_repo(full, PULLS, "pull requests", &query, branch);
        let is_mine = |pull: &&Value| pull["viewerDidAuthor"] == true;
        let doc = |body: &Value| {
            // The fork of a stranger can have a branch of the same name. The newest
            // one that is open says what happens now; closed ones are history.
            let here = body["here"]["nodes"].list().iter();
            let here = here.filter(|pull| pull["isCrossRepository"] != true || is_mine(pull));
            let here = here.collect::<Vec<_>>();
            let here = here.iter().find(|pull| pull["state"] == "OPEN").or(here.first()).copied();
            let open = body["open"]["nodes"].list();
            let others = open
                .iter()
                .filter(|pull| Some(&pull["number"]) != here.map(|here| &here["number"]));
            let (yours, others) = others.partition::<Vec<_>, _>(is_mine);
            let missing = branch.filter(|_| here.is_none());
            let mut blocks = Vec::new();
            blocks.extend(missing.map(|name| Block::note(format!("No pull request for {name}"))));
            for (title, pulls) in
                [("This branch", Vec::from_iter(here)), ("Yours", yours), ("Open", others)]
            {
                if !pulls.is_empty() {
                    blocks.push(Block::items(
                        title,
                        pulls.into_iter().filter_map(|pull| pulls::pull(pull, full)),
                    ));
                }
            }
            self.list(blocks, full, PULLS, &body["open"])
        };
        self.show(&[ask], |answers| answers[0].as_ref().map(doc)).map(drop)
    }

    pub fn issues(&self, full: &str) -> Result<(), Fault> {
        const QUERY: &str = "query($owner:String!,$name:String!){\
            repository(owner:$owner,name:$name){hasIssuesEnabled \
            issues(states:OPEN,first:50,orderBy:{field:UPDATED_AT,direction:DESC}){totalCount \
            nodes{number title url createdAt updatedAt author{login avatarUrl(size:64)} comments{totalCount} \
            repository{nameWithOwner} \
            labels(first:4){nodes{name}} assignees(first:5){nodes{login}}}}}}";
        let ask = about_repo(full, ISSUES, "issues", QUERY, None);
        let me = lists::known_me(self.api).map(|me| me.login);
        let is_yours = |issue: &&Value| {
            let mut all = issue["assignees"]["nodes"].list().iter();
            me.is_some() && all.any(|one| one["login"].as_str() == me.as_deref())
        };
        let doc = |body: &Value| {
            if body["hasIssuesEnabled"] == false {
                return Doc::of([Block::note("This repo has no issues page")]);
            }
            let issues = body["issues"]["nodes"].list();
            let (yours, others) = issues.iter().partition::<Vec<_>, _>(is_yours);
            let groups = [("Yours", yours), ("Open", others)].into_iter();
            let groups = groups.filter(|(_, issues)| !issues.is_empty());
            let blocks = groups.map(|(title, issues)| {
                Block::items(
                    title,
                    issues.into_iter().filter_map(|issue| pulls::issue(issue, full)),
                )
            });
            self.list(blocks.collect(), full, ISSUES, &body["issues"])
        };
        self.show(&[ask], |answers| answers[0].as_ref().map(doc)).map(drop)
    }

    /// One pull request or issue. For REST, both are issues.
    pub fn numbered(&self, full: &str, number: &str) -> Result<(), Fault> {
        let path = format!("repos/{}/issues/{number}", full.to_lowercase());
        let asks = [
            Ask::rest(format!("No page of #{number}"), path.clone()),
            Ask::rest(format!("No comments of #{number}"), format!("{path}/comments?per_page=50")),
        ];
        let doc = |answers: &[Option<Value>]| {
            let body = answers[0].as_ref()?;
            let time = body["created_at"].time().map(|time| ago(time, self.api.now()));
            let author = body["user"]["login"].text().map(|name| Fact::new("\u{f415}", name));
            let time = time.map(|time| Fact::new("\u{f43a}", time));
            let text = |node: &Value| Block::Markdown {
                text: node["body"].text().unwrap_or("Without a text").to_string(),
                base: Some(page(full)),
                pictures: None,
            };
            let mut blocks = vec![Block::title(body["title"].text().unwrap_or_default())];
            blocks.push(Block::facts(author.into_iter().chain(time)));
            blocks.push(text(body));
            for comment in answers[1].iter().flat_map(|all| all.list()) {
                let name = comment["user"]["login"].text().unwrap_or("Someone");
                let when = comment["created_at"].time().map(|time| ago(time, self.api.now()));
                blocks.push(Block::rows(&join([Some(name), when.as_deref()]), []));
                blocks.push(text(comment));
            }
            Some(Doc { blocks })
        };
        self.show(&asks, doc).map(drop)
    }

    /// The end of a page: `all` has the open ones and their number.
    fn list(&self, mut blocks: Vec<Block>, full: &str, tab: &str, all: &Value) -> Doc {
        let total = all["totalCount"].count();
        if total == 0 {
            let what = if tab == PULLS { "pull requests" } else { "issues" };
            blocks.push(Block::note(format!("No open {what}")));
        }
        let shown = all["nodes"].list().len();
        blocks.extend(rest(total, shown, format!("{}/{tab}", page(full))));
        Doc { blocks }
    }
}
