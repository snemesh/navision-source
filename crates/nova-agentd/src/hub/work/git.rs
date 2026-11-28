// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What git says of one session's folder for its project's status
//! ([`nova_agent::work::Git`]): the branch, the files not committed, the
//! commits the main branch has not, what no remote has, and whether the
//! folder is a worktree of ours. Blocks on git: runs on the status's own
//! thread ([`super`]), never on the actor. Nothing is fetched, so the main
//! branch and the remotes are as the repository last heard of them; no
//! timeout, as for every local git here ([`crate::hub::worktree::git`]).

use crate::hub::worktree::git::{self, git};
use nova_agent::{work::Git, worktree::Tree};
use std::path::{Path, PathBuf};

/// The branches tried as the main one, after the remote's own HEAD.
const MAINS: [&str; 4] = ["origin/main", "origin/master", "main", "master"];

/// The repository (its main folder) `cwd` is in and what git says of
/// `cwd`; `None`: not in git.
pub(super) fn facts(cwd: &Path) -> Result<Option<(PathBuf, Git)>, String> {
    let Some(repo) = git::repo(cwd)? else { return Ok(None) };
    let branch = git(cwd, ["symbolic-ref", "-q", "--short", "HEAD"]).map(|b| b.trim().to_string()).unwrap_or_default();
    let status = git(cwd, ["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    let changed = status.split('\0').filter(|e| e.len() > 3).count();
    let main = main_branch(cwd);
    let ahead = if main.is_empty() { 0 } else { count(cwd, &[&format!("{main}..HEAD")])? };
    let tree = Tree::of(cwd).filter(git::ours);
    let made = match tree.as_ref().and_then(git::start) {
        Some(start) => Some(count(cwd, &[&format!("{start}..HEAD")])?),
        None => None,
    };
    let unpushed = match &tree {
        Some(tree) => git::unpushed(tree)?,
        None => count(cwd, &["HEAD", "--not", "--remotes"])?,
    };
    let own_tree = tree.is_some();
    Ok(Some((repo.main, Git { branch, own_tree, changed, main, ahead, made, unpushed, ..Git::default() })))
}

/// The main branch to compare with: the remote's HEAD («origin/main»),
/// else the first of [`MAINS`] there is; empty when none is.
fn main_branch(cwd: &Path) -> String {
    if let Ok(head) = git(cwd, ["rev-parse", "--abbrev-ref", "origin/HEAD"]) {
        let head = head.trim();
        if !head.is_empty() && head != "origin/HEAD" {
            return head.to_string();
        }
    }
    MAINS.iter().find(|m| git(cwd, ["rev-parse", "--verify", "-q", &format!("{m}^{{commit}}")]).is_ok()).map_or_else(String::new, |m| m.to_string())
}

/// `git rev-list --count` of `range`.
fn count(cwd: &Path, range: &[&str]) -> Result<usize, String> {
    let n = git(cwd, ["rev-list", "--count"].iter().chain(range))?;
    n.trim().parse().map_err(|_| crate::words::tree::commits_uncounted(&n.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::worktree::git::tests::{commit, repo_at};

    #[test]
    fn a_worktree_tells_its_branch_changes_and_commits_main_has_not() {
        let repo = repo_at("work-facts");
        let r = git::repo(&repo).unwrap().unwrap();
        let tree = git::make(&repo, &r, "s9", nova_agent::wire::Base::Head).unwrap();
        let (main, fresh) = facts(&tree.path).unwrap().unwrap();
        assert_eq!(main, r.main);
        assert_eq!((fresh.branch.as_str(), fresh.own_tree, fresh.main.as_str()), ("nova/s9", true, "main"));
        assert_eq!((fresh.changed, fresh.ahead, fresh.made, fresh.unpushed), (0, 0, Some(0), 0), "nothing yet");
        commit(&tree.path, "b.txt");
        commit(&tree.path, "c.txt");
        std::fs::write(tree.path.join("d.txt"), "d").unwrap();
        let (_, worked) = facts(&tree.path).unwrap().unwrap();
        assert_eq!((worked.changed, worked.ahead, worked.made, worked.unpushed), (1, 2, Some(2), 2), "{worked:?}");
        // Merged into main: nothing of it is ahead any more.
        assert!(std::process::Command::new("git").arg("-C").arg(&repo).args(["merge", "-q", "--ff-only", "nova/s9"]).status().unwrap().success());
        let (_, merged) = facts(&tree.path).unwrap().unwrap();
        assert_eq!((merged.ahead, merged.made), (0, Some(2)));
        let (_, checkout) = facts(&repo).unwrap().unwrap();
        assert_eq!((checkout.branch.as_str(), checkout.own_tree, checkout.made), ("main", false, None));
        let plain = std::env::temp_dir().join(format!("nova-work-plain-{}", std::process::id()));
        std::fs::create_dir_all(&plain).unwrap();
        assert!(facts(&plain).unwrap().is_none(), "not in git");
        let _ = std::fs::remove_dir_all(plain);
        let _ = std::fs::remove_dir_all(repo);
    }
}
