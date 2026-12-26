//! The address of a remote, in the many ways to write one.

/// Such as `github.com` and `acorn/tidepool`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub host: String,
    pub path: String,
}

impl Remote {
    /// `None` for a folder on this disk. A name or password in the address
    /// stays out.
    pub fn parse(url: &str) -> Option<Self> {
        let url = url.trim();
        let (host, path) = match url.split_once("://") {
            Some(("file", _)) => return None,
            Some((_, rest)) => rest.split_once('/')?,
            // `git@github.com:acorn/tidepool.git`
            None => url
                .split_once(':')
                .filter(|(host, _)| !host.contains('/'))?,
        };
        let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
        let host = host.split(':').next()?.to_lowercase();
        let host = match host.as_str() {
            "ssh.github.com" | "www.github.com" => "github.com".to_string(),
            _ => host,
        };
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        (!host.is_empty() && !path.is_empty()).then(|| Self {
            host,
            path: path.to_string(),
        })
    }

    /// The name of the repo in every source.
    pub fn same_as(&self) -> String {
        format!("git:{}/{}", self.host, self.path).to_lowercase()
    }

    /// Everything before the last part.
    pub fn owner(&self) -> Option<&str> {
        self.path.rsplit_once('/').map(|(owner, _)| owner)
    }

    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// The page of the repo. A short name from the ssh config has none.
    pub fn page(&self) -> Option<String> {
        self.host
            .contains('.')
            .then(|| format!("https://{}/{}", self.host, self.path))
    }

    pub fn branch_page(&self, branch: &str) -> Option<String> {
        let between = if self.host.contains("gitlab") {
            "/-/tree/"
        } else {
            "/tree/"
        };
        Some(format!("{}{between}{}", self.page()?, web(branch)))
    }

    pub fn commit_page(&self, id: &str) -> Option<String> {
        let between = if self.host.contains("gitlab") {
            "/-/commit/"
        } else {
            "/commit/"
        };
        Some(format!("{}{between}{id}", self.page()?))
    }

    /// Where the host keeps the commits of a pull request.
    pub fn pull_ref(&self, number: u64) -> String {
        if self.host.contains("gitlab") {
            format!("refs/merge-requests/{number}/head")
        } else {
            format!("refs/pull/{number}/head")
        }
    }
}

/// Only what would end the path of an address.
fn web(branch: &str) -> String {
    branch
        .replace('%', "%25")
        .replace('#', "%23")
        .replace('?', "%3F")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_repo_has_one_name() {
        for url in [
            "https://github.com/Acorn/tidepool.git",
            "https://me:secret@github.com/acorn/tidepool",
            "git@github.com:acorn/tidepool.git",
            "ssh://git@ssh.github.com:443/acorn/tidepool.git",
            "org-12@github.com:acorn/tidepool/",
        ] {
            let remote = Remote::parse(url).expect(url);
            assert_eq!(remote.same_as(), "git:github.com/acorn/tidepool", "{url}");
            assert!(!format!("{remote:?}").contains("secret"));
        }
        for url in [
            "/code/tidepool",
            "../tidepool",
            "file:///code/x",
            "",
            "./a:b/c",
        ] {
            assert_eq!(Remote::parse(url), None, "{url}");
        }
    }

    #[test]
    fn pages_follow_the_host() {
        let remote = Remote::parse("git@github.com:acorn/tidepool.git").expect("valid");
        assert_eq!(
            remote.branch_page("fix/#12").as_deref(),
            Some("https://github.com/acorn/tidepool/tree/fix/%2312")
        );
        let lab = Remote::parse("https://gitlab.com/a/b/c.git").expect("valid");
        assert_eq!((lab.owner(), lab.name()), (Some("a/b"), "c"));
        assert!(lab
            .commit_page("1f")
            .is_some_and(|page| page.contains("/-/commit/1f")));
        let short = Remote::parse("git@work:acorn/tidepool").expect("valid");
        assert_eq!(short.page(), None);
    }
}
