//! Git: what a repo has, and what can be done with it. A plain clone and a
//! bare repo with worktrees can do the same things.

#[cfg(test)]
pub(crate) mod fixture;
mod new;
mod place;
pub mod read;
pub mod remote;
pub mod run;
mod want;
mod worktree;

use navgator_core::plugin::{Info, Plugin};

pub const ID: &str = "git";

#[derive(Default)]
pub struct Git {}

impl Plugin for Git {
    fn info(&self) -> Info {
        Info {
            id: "git".to_string(),
            name: "Git".to_string(),
            ..Info::default()
        }
    }
}
