// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a session's git worktree lies and what it is called: the layout
//! the service makes them by (`nova-agentd`, `hub/worktree`) and the window
//! reads a session's folder by.
//!
//! A worktree is `<repository>/.nova/worktrees/<name>` on branch
//! `nova/<name>`, as Claude Code's `.claude/worktrees/<name>` on
//! `worktree-<name>`: inside the repository, so the agent's cage, the disk
//! and the sidebar's project group are the repository's; `.nova/` is in the
//! repository's own `.git/info/exclude`, so nothing shows in `git status`
//! and nothing is committed. Its state is in git's own metadata, not in the
//! session: the commit it started from is `nova-base` in the worktree's git
//! folder (`.git/worktrees/<name>/`), and it is locked with
//! [`LOCK_REASON`] while it exists, so `git worktree prune` and other
//! tools' sweeps leave it. A session in one only remembers its folder.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The folder of worktrees in a repository.
pub const DIR: &str = ".nova/worktrees";
/// What `.git/info/exclude` gets, so the worktrees are no untracked files.
pub const EXCLUDE: &str = "/.nova/";
/// The prefix of a worktree's branch.
pub const BRANCH: &str = "nova/";
/// The file in the worktree's git folder that holds the commit it started from.
pub const MARKER: &str = "nova-base";
/// What `git worktree lock` says of ours.
/// ASCII: `git worktree list` quotes anything else.
pub const LOCK_REASON: &str = "nova-agentd: a session of the assistant works here";

/// A worktree of ours, read from a path in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tree {
    /// The repository it belongs to (its main folder).
    pub repo: PathBuf,
    pub name: String,
    /// Its folder.
    pub path: PathBuf,
}

impl Tree {
    pub fn new(repo: &Path, name: &str) -> Tree {
        Tree { repo: repo.to_path_buf(), name: name.into(), path: repo.join(DIR).join(name) }
    }

    /// The worktree whose folder `path` is or is in; `None` for any other path.
    pub fn of(path: &Path) -> Option<Tree> {
        let s = path.to_str()?;
        let at = s.find(&format!("/{DIR}/"))?;
        let repo = &s[..at];
        let name = s[at + DIR.len() + 2..].split('/').next().filter(|n| !n.is_empty())?;
        Some(Tree::new(Path::new(repo), name))
    }

    pub fn branch(&self) -> String {
        format!("{BRANCH}{}", self.name)
    }
}

/// What became of a reopened session's worktree
/// ([`crate::wire::Message::Reopened`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeBack {
    /// Its folder, as the session had it.
    pub path: String,
    pub branch: String,
    pub how: Back,
}

/// How a reopened session's worktree is there again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Back {
    /// Its folder was still there.
    There,
    /// The archive had removed it: made again from its branch (or the
    /// remote's copy of it), with its commits.
    FromBranch,
    /// The archive had removed it and its branch: made again from the
    /// repository's HEAD on a new branch of that name. Its earlier work is
    /// not in it (there was none when it was archived, or it was merged).
    Fresh,
    /// Not made again (`why`): the session works in the repository's own
    /// folder (`cwd`) now, in a new conversation of its agent.
    Lost { why: String, cwd: String },
    /// Not looked at (a shape this build does not know).
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_in_a_worktree_names_it() {
        let t = Tree::of(Path::new("/home/u/web/.nova/worktrees/s12/src/lib")).unwrap();
        assert_eq!((t.repo.as_path(), t.name.as_str(), t.path.as_path()), (Path::new("/home/u/web"), "s12", Path::new("/home/u/web/.nova/worktrees/s12")));
        assert_eq!(t.branch(), "nova/s12");
        assert_eq!(Tree::of(Path::new("/home/u/web/.nova/worktrees/s12")), Some(t));
        for other in ["/home/u/web", "/home/u/web/.nova/worktrees", "/home/u/web/.nova/worktrees/", "/home/u/.claude/worktrees/x"] {
            assert_eq!(Tree::of(Path::new(other)), None, "{other}");
        }
    }

    #[test]
    fn what_became_of_a_worktree_goes_over_the_wire() {
        let back = TreeBack { path: "/r/.nova/worktrees/s1".into(), branch: "nova/s1".into(), how: Back::Lost { why: "git".into(), cwd: "/r".into() } };
        let line = serde_json::to_string(&back).unwrap();
        assert_eq!(serde_json::from_str::<TreeBack>(&line).unwrap(), back);
        let newer = r#"{"path":"/p","branch":"b","how":{"kind":"borrowed"}}"#;
        assert_eq!(serde_json::from_str::<TreeBack>(newer).unwrap().how, Back::Unknown, "a newer service's word");
    }
}
