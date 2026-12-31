//! The words of the launcher, which its plugins share. The engine has a few of
//! its own, and they come along here.

use navgator_core::plugin::Kind;

/// Words for `Item::kind`.
pub mod kind {
    pub use navgator_core::item::kind::*;

    pub const REPO: &str = "repo";
    pub const WORKTREE: &str = "worktree";
    /// A branch without a checkout.
    pub const BRANCH: &str = "branch";
    pub const APP: &str = "app";
    /// Something that the user copied.
    pub const CLIP: &str = "clip";
}

/// Words for `Item::flags`, which `is:` finds.
pub mod flag {
    pub use navgator_core::item::flag::*;

    pub const DIRTY: &str = "dirty";
    pub const FORK: &str = "fork";
    pub const PRIVATE: &str = "private";
    pub const STARRED: &str = "starred";
    /// The user has a commit or a pull request in it.
    pub const CONTRIBUTED: &str = "contributed";
    /// A fork without a push since it was made.
    pub const UNTOUCHED: &str = "untouched";
    pub const TEMPLATE: &str = "template";
}

/// What the kinds of a project are, for every plugin that brings some.
pub fn kinds() -> Vec<Kind> {
    vec![
        Kind::new(kind::REPO, "Repo", "").picture("\u{f401}").far().obvious(),
        Kind::new(kind::WORKTREE, "Worktree", "\u{e725}")
            .picture("\u{e725}")
            .copies("branch")
            .obvious(),
        Kind::new(kind::BRANCH, "Branch", "").picture("\u{f0c2}").brief(),
        Kind::new(kind::GROUP, "Folder of projects", "").obvious(),
        Kind::new(kind::FOLDER, "Folder", ""),
        Kind::new(kind::FILE, "File", ""),
    ]
}

/// The creators of git that other plugins hand over to, and their fields.
pub mod git {
    pub const PLUGIN: &str = "git";
    /// Needs [`ADDRESS`].
    pub const CLONE: &str = "clone";
    /// Near a repo. Needs [`BRANCH`].
    pub const WORKTREE: &str = "worktree";
    /// The address of a repo, such as `https://github.com/owner/name`.
    pub const ADDRESS: &str = "url";
    /// A branch here or on the remote, a new name, or `#12` for a pull request.
    pub const BRANCH: &str = "branch";
}
