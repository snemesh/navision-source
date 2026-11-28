// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A session's work read from git and GitHub for [`super::Found`]: its
//! folder (there, gone, its own worktree or not) and every branch it
//! worked on. Blocks on git and on the pull request source: runs on a
//! thread of its own, never on the actor. Nothing is fetched: «pushed» and
//! «merged» are as the repository last heard of its remotes. No timeout,
//! as for every local git here ([`crate::hub::worktree::git`]); the pull
//! requests have their source's own ([`nova_agent::work::Gh`]).
//!
//! The branches of a session: the one its folder is on (or «HEAD», when
//! detached); the one the service made its worktree with; those its
//! worktree's own HEAD went through, as git's reflog of it remembers
//! (a task that moved to `nova/s230-live3` and back) — only of a worktree,
//! since the main checkout's HEAD is everyone's. A folder deleted since
//! leaves the branches named after it (`nova/s130`, Claude Code's
//! `example-org/demo-project`), looked for in its repository or,
//! when the path no longer tells it, in its project's folders.

use super::{Branch, Found, Place};
use crate::hub::worktree::git::{self, git};
use nova_agent::{work::Pull, worktree::Tree};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// The name a detached HEAD goes by among the branches.
pub(in crate::hub) const DETACHED: &str = "HEAD";

/// The work of a session in folder `cwd`; `repos`: its project's folders,
/// where a deleted folder's branches are looked for; `others`: the folders
/// of the sessions at work outside its tree ([`crate::hub::Hub::others_at_work`]); `pulls`: the pull requests
/// of a repository (its main folder). `Err`: git could not tell.
pub(in crate::hub) fn read(
    cwd: &Path,
    repos: &[String],
    others: &[String],
    pulls: &mut dyn FnMut(&Path) -> Result<Vec<Pull>, String>,
) -> Result<Found, String> {
    let (repo, dir, mut found, names, start) = if cwd.exists() {
        let Some(repo) = git::repo(cwd)? else { return Ok(Found { place: Place::OutsideGit, ..Found::default() }) };
        let status = git(cwd, ["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
        let changed = status.split('\0').filter(|e| e.len() > 3).count();
        let tree = Tree::of(cwd).filter(git::ours);
        let place = match &tree {
            Some(t) => Place::Own { shared: shared(t, others) },
            None => Place::Theirs,
        };
        let mut names = vec![current(cwd)];
        names.extend(tree.as_ref().map(Tree::branch));
        if repo.top != repo.main {
            names.extend(walked(cwd));
        }
        let start = tree.as_ref().and_then(git::start);
        (repo.main, cwd.to_path_buf(), Found { place, changed, ..Found::default() }, names, start)
    } else {
        let Some(repo) = repo_of_gone(cwd, repos) else { return Ok(Found { place: Place::Gone, ..Found::default() }) };
        let names = cwd.file_name().map(|n| named_after(&repo, &n.to_string_lossy())).unwrap_or_default();
        (repo.clone(), repo, Found { place: Place::Gone, ..Found::default() }, names, None)
    };
    let local = local_branches(&repo)?;
    let mut seen = BTreeSet::new();
    let names: Vec<String> = names.into_iter().filter(|n| (n == DETACHED && cwd.exists()) || local.contains(n)).filter(|n| seen.insert(n.clone())).collect();
    found.has_remote = git(&repo, ["remote"]).is_ok_and(|r| !r.trim().is_empty());
    found.main = default_branch(&dir).or_else(|| (!found.has_remote).then(|| main_head(&repo)).flatten()).unwrap_or_default();
    for name in names {
        found.branches.push(branch(&dir, &name, &found.main, start.as_deref())?);
    }
    let unmerged_pushed = |b: &Branch| b.left > 0 && b.unpushed == 0;
    if found.branches.iter().any(unmerged_pushed) {
        match pulls(&repo) {
            Ok(list) => {
                for b in found.branches.iter_mut().filter(|b| unmerged_pushed(b)) {
                    b.pull = list.iter().find(|p| p.branch == b.name).cloned();
                }
            }
            Err(why) => found.pulls_unknown = why,
        }
    }
    Ok(found)
}

/// Branch `name` in `dir`'s repository counted against the default branch
/// `main` and the worktree's `start`.
fn branch(dir: &Path, name: &str, main: &str, start: Option<&str>) -> Result<Branch, String> {
    let rev = if name == DETACHED { DETACHED.to_string() } else { format!("refs/heads/{name}") };
    let not: Vec<String> = [main, start.unwrap_or_default()].iter().filter(|r| !r.is_empty()).map(|r| format!("^{r}")).collect();
    let left = count(dir, std::iter::once(rev.clone()).chain(not.iter().cloned()))?;
    let unpushed = count(dir, std::iter::once(rev.clone()).chain(not.iter().cloned()).chain(["--not".into(), "--remotes".into()]))?;
    let made = match start {
        Some(s) => Some(count(dir, [rev, format!("^{s}")])?),
        None => None,
    };
    Ok(Branch { name: name.to_string(), left, made, unpushed, pull: None })
}

/// `git rev-list --count` of `revs` in `dir`.
fn count<I: IntoIterator<Item = String>>(dir: &Path, revs: I) -> Result<usize, String> {
    let args: Vec<String> = ["rev-list".to_string(), "--count".into()].into_iter().chain(revs).collect();
    let n = git(dir, &args)?;
    n.trim().parse().map_err(|_| crate::words::tree::commits_uncounted(&n.trim()))
}

/// The branch `dir` is on, or [`DETACHED`].
fn current(dir: &Path) -> String {
    git(dir, ["symbolic-ref", "-q", "--short", "HEAD"]).map(|b| b.trim().to_string()).ok().filter(|b| !b.is_empty()).unwrap_or_else(|| DETACHED.into())
}

/// The names the HEAD of worktree `dir` went through, as its own reflog
/// remembers them; not all are branches (a commit checked out detached).
fn walked(dir: &Path) -> Vec<String> {
    let Ok(log) = git(dir, ["reflog", "show", "--format=%gs", "HEAD"]) else { return Vec::new() };
    log.lines().flat_map(moved).collect()
}

/// The names one reflog line moves between: «checkout: moving from A to B»,
/// «rebase (finish): returning to refs/heads/X».
fn moved(line: &str) -> Vec<String> {
    if let Some(rest) = line.strip_prefix("checkout: moving from ") {
        return rest.split_once(" to ").map(|(a, b)| vec![a.trim().to_string(), b.trim().to_string()]).unwrap_or_default();
    }
    let returned = line.starts_with("rebase").then(|| line.split_once(": returning to refs/heads/")).flatten();
    returned.map(|(_, b)| vec![b.trim().to_string()]).unwrap_or_default()
}

/// The repository's local branches.
fn local_branches(repo: &Path) -> Result<BTreeSet<String>, String> {
    Ok(git(repo, ["for-each-ref", "--format=%(refname:short)", "refs/heads"])?.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect())
}

/// The repository (its main folder) a deleted folder `cwd` was of: the one
/// its path names (a worktree of ours), else the first of its project's
/// folders `repos` that is in git.
fn repo_of_gone(cwd: &Path, repos: &[String]) -> Option<PathBuf> {
    let named = Tree::of(cwd).map(|t| t.repo);
    named.into_iter().chain(repos.iter().map(PathBuf::from)).filter(|p| p.exists()).find_map(|p| git::repo(&p).ok().flatten().map(|r| r.main))
}

/// The branches named after folder `name`, as worktrees name theirs:
/// `nova/<name>` (ours), `<prefix>/<name>` and `worktree-<name>` (Claude
/// Code's), or the name itself.
fn named_after(repo: &Path, name: &str) -> Vec<String> {
    let (tail, claude) = (format!("/{name}"), format!("worktree-{name}"));
    local_branches(repo).unwrap_or_default().into_iter().filter(|b| b == name || b.ends_with(&tail) || *b == claude).collect()
}

/// Whether one of `others` (sessions at work outside the archived tree) works in worktree `tree`.
fn shared(tree: &Tree, others: &[String]) -> bool {
    others.iter().any(|b| Tree::of(Path::new(b)).is_some_and(|t| t.path == tree.path))
}

/// The remote's default branch as last fetched (`origin/main`): the remote
/// `HEAD` of `origin`, else of any remote, else `origin/main` or
/// `origin/master` if there is one. `None`: no remote knows one.
fn default_branch(dir: &Path) -> Option<String> {
    let named = |args: &[&str]| git(dir, args).ok().and_then(|s| s.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from));
    named(&["symbolic-ref", "-q", "--short", "refs/remotes/origin/HEAD"])
        .or_else(|| named(&["for-each-ref", "--format=%(symref:short)", "refs/remotes/*/HEAD"]))
        .or_else(|| {
            let known = |b: &&str| git(dir, ["rev-parse", "--verify", "--quiet", &format!("refs/remotes/{b}")]).is_ok();
            ["origin/main", "origin/master"].into_iter().find(known).map(String::from)
        })
}

/// The branch the repository's main checkout is on, for a repository with
/// no remote: work merged there is not lost.
fn main_head(repo: &Path) -> Option<String> {
    git(repo, ["symbolic-ref", "-q", "--short", "HEAD"]).ok().map(|b| b.trim().to_string()).filter(|b| !b.is_empty())
}

#[cfg(test)]
mod tests {
    use super::moved;

    #[test]
    fn a_reflog_line_names_where_head_moved() {
        assert_eq!(moved("checkout: moving from nova/s230 to nova/s230-talk"), ["nova/s230", "nova/s230-talk"]);
        assert_eq!(moved("rebase (finish): returning to refs/heads/nova/s197-latency"), ["nova/s197-latency"]);
        assert!(moved("commit: check-input-latency: no bounds").is_empty());
        assert!(moved("commit: docs: checkout: moving from a to b").is_empty(), "a commit's words are no move");
    }
}
