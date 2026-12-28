//! The open pull requests and issues of a repo.

use super::*;

impl Desk<'_> {
    pub fn pulls(&self, full: &str, branch: Option<&str>) -> Result<(), Fault> {
        const QUERY: &str = "query($owner:String!,$name:String!,$branch:String!,$one:Boolean!){\
            repository(owner:$owner,name:$name){\
            here:pullRequests(headRefName:$branch,first:20,orderBy:{field:CREATED_AT,direction:DESC})\
            @include(if:$one){nodes{...P}}\
            open:pullRequests(states:OPEN,first:40,orderBy:{field:UPDATED_AT,direction:DESC}){\
            totalCount nodes{...P}}}}\
            fragment P on PullRequest{number title url state isDraft isCrossRepository viewerDidAuthor \
            updatedAt reviewDecision author{login} \
            commits(last:1){nodes{commit{statusCheckRollup{state}}}}}";
        let ask = about_repo(full, PULLS, "pull requests", QUERY, branch);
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
                    blocks.push(Block::rows(title, pulls.into_iter().map(|pull| self.pull(pull))));
                }
            }
            self.list(blocks, full, PULLS, &body["open"])
        };
        self.show(&[ask], |answers| answers[0].as_ref().map(doc)).map(drop)
    }

    fn pull(&self, pull: &Value) -> Row {
        let (icon, state, tone) = match (pull["state"].as_str(), pull["isDraft"] == true) {
            (Some("MERGED"), _) => ("\u{f419}", "merged", Tone::Purple),
            (Some("CLOSED"), _) => ("\u{f407}", "closed", Tone::Bad),
            (_, true) => ("\u{f4dd}", "draft", Tone::Quiet),
            _ => ("\u{f407}", "", Tone::Good),
        };
        let commit = &pull["commits"]["nodes"][0]["commit"];
        let (checks, tone) = match commit["statusCheckRollup"]["state"].as_str() {
            Some("FAILURE" | "ERROR") => ("checks fail", Tone::Bad),
            Some("PENDING" | "EXPECTED") => ("checks run", Tone::Wait),
            _ => ("", tone),
        };
        let review = match pull["reviewDecision"].as_str() {
            Some("APPROVED") => "approved",
            Some("CHANGES_REQUESTED") => "changes requested",
            _ => "",
        };
        self.row(pull, icon, tone, [state, checks, review])
    }

    pub fn issues(&self, full: &str) -> Result<(), Fault> {
        const QUERY: &str = "query($owner:String!,$name:String!){\
            repository(owner:$owner,name:$name){hasIssuesEnabled \
            issues(states:OPEN,first:50,orderBy:{field:UPDATED_AT,direction:DESC}){totalCount \
            nodes{number title url updatedAt author{login} comments{totalCount} \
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
                Block::rows(title, issues.into_iter().map(|issue| self.issue(issue)))
            });
            self.list(blocks.collect(), full, ISSUES, &body["issues"])
        };
        self.show(&[ask], |answers| answers[0].as_ref().map(doc)).map(drop)
    }

    fn issue(&self, issue: &Value) -> Row {
        let labels = issue["labels"]["nodes"].list().iter();
        let labels = labels.filter_map(|label| label["name"].as_str()).collect::<Vec<_>>();
        let talk = match issue["comments"]["totalCount"].count() {
            0 => String::new(),
            1 => "1 comment".to_string(),
            count => format!("{count} comments"),
        };
        self.row(issue, "\u{f41b}", Tone::Good, [&labels.join(", "), &talk, ""])
    }

    fn row(&self, node: &Value, icon: &str, tone: Tone, more: [&str; 3]) -> Row {
        let time = node["updatedAt"].time().map(|time| ago(time, self.api.now()));
        let author = node["author"]["login"].text();
        let about = join(more.map(Some).into_iter().chain([author, time.as_deref()]));
        let title = node["title"].as_str().unwrap_or_default();
        let row = Row::new(icon, format!("#{} {title}", node["number"]));
        row.about(about).tone(tone).to(node["url"].text().map(Link::url))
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
