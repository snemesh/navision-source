// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a worktree the service makes starts: one place for all of them —
//! a dispatcher's task, a subtask, a chat's «Рабочее дерево», a worktree
//! made again on reopen or on a move (#1292).
//!
//! The main checkout's own `main` is no base: it moves only when someone
//! pulls it, and stood a whole day behind while tasks began on it and took
//! long-fixed bugs for bugs of `main` (#1271). So:
//!
//! - [`Base::Remote`] (a dispatcher's task, a project's new chat): `git
//!   fetch origin` first, then the remote's main line (`origin/HEAD`, else
//!   `origin/main`, `origin/master`).
//! - [`Base::Head`] in a worktree (a subtask in its parent's): that
//!   worktree's HEAD, the parent's work as it is. Nothing is fetched.
//! - [`Base::Head`] in the main checkout (a chat in the user's folder):
//!   its HEAD when it holds commits the remote's line lacks (the user's
//!   work); when it is only behind, the fresh line, which holds all of it.
//! - A repository without `origin`: HEAD, as before.
//!
//! A fetch that fails (no network, a lock taken by another fetch) leaves
//! the line as last fetched: the worktree starts there all the same and
//! says so ([`Start::stale`]), in the chat and to its agent.
//!
//! No timeout on the fetch as a whole: a big one over a slow link takes
//! minutes and is waited for while it moves. A stalled one ends:
//! [`STALL_SECS`] without a byte over http(s), or without an answer of the
//! ssh server. It never waits for a person: no terminal prompt, ssh in
//! batch mode. Runs on the worktree's thread, never on the actor.

use super::git::{git, Repo};
use nova_agent::{wire::Base, worktree::Tree};
use std::{
    path::Path,
    process::{Command, Stdio},
    sync::Mutex,
};

/// The remote whose main line tasks start from.
const REMOTE: &str = "origin";
/// The names of that line, in the order they are tried: what the remote
/// calls its default branch, else the usual names.
const LINES: [&str; 3] = ["origin/HEAD", "origin/main", "origin/master"];
/// How long a fetch may stall before it is given up, in seconds: no byte
/// for a minute is a dead link, not a slow one (a slow link still moves).
const STALL_SECS: u32 = 60;
/// The file in the worktree's git folder that says where it started, for
/// its agent ([`told`]); next to [`nova_agent::worktree::MARKER`].
const STORY: &str = "nova-base-story";

/// One fetch at a time: two at once in one repository fight over the
/// lock of the same remote-tracking ref, and one of them fails.
static FETCHING: Mutex<()> = Mutex::new(());

/// Where a worktree starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Start {
    /// The commit.
    pub commit: String,
    /// What it is: `origin/main`, `HEAD`.
    pub from: String,
    /// Why the remote's line may be old: the fetch failed, in git's words.
    pub stale: Option<String>,
}

impl Start {
    /// The commit, short, with what it is: «origin/main 1a2b3c4d».
    pub fn shown(&self) -> String {
        format!("{} {}", self.from, short(&self.commit))
    }

    /// What its agent is told of it.
    pub fn note(&self) -> String {
        match &self.stale {
            None => format!("It starts from {}.", self.shown()),
            Some(why) => format!(
                "It starts from {}, as last fetched: `git fetch {REMOTE}` failed ({why}), so the remote may have newer commits. \
                 Fetch and rebase onto the remote's main line before you trust that a failure is in its code.",
                self.shown()
            ),
        }
    }
}

/// Where a worktree of `repo` asked for from `cwd` starts (the rules in
/// the module's words). Blocks on git and the network: on a thread.
pub fn start(cwd: &Path, repo: &Repo, base: Base) -> Result<Start, String> {
    let head = || commit(cwd, "HEAD").map(|commit| Start { commit, from: "HEAD".into(), stale: None });
    let in_worktree = repo.top != repo.main;
    if (base == Base::Head && in_worktree) || !has_remote(repo) {
        return head();
    }
    let stale = fetch(repo).err();
    let Some((from, line)) = LINES.iter().find_map(|l| commit(&repo.main, l).ok().map(|c| (named(repo, l), c))) else {
        return head();
    };
    let fresh = Start { commit: line, from, stale };
    match base {
        Base::Remote => Ok(fresh),
        Base::Head => match head() {
            // Commits the line lacks: the user's own work, started from as it is.
            Ok(own) if !is_ancestor(repo, &own.commit, &fresh.commit) => Ok(own),
            _ => Ok(fresh),
        },
    }
}

/// Write down for `tree`'s agent where it started ([`told`]).
pub fn write_story(gitdir: &Path, start: &Start) -> std::io::Result<()> {
    std::fs::write(gitdir.join(STORY), start.note())
}

/// What `tree`'s agent is told of its start, as [`write_story`] wrote it:
/// two small local reads, when the agent starts.
pub fn told(tree: &Tree) -> Option<String> {
    let dot_git = std::fs::read_to_string(tree.path.join(".git")).ok()?;
    let gitdir = dot_git.trim().strip_prefix("gitdir:")?.trim();
    // Relative to the worktree when git wrote it so (`worktree.useRelativePaths`, git 2.48); an absolute one stays.
    let story = std::fs::read_to_string(tree.path.join(gitdir).join(STORY)).ok()?;
    Some(story.trim().to_string()).filter(|s| !s.is_empty())
}

/// `git fetch origin` in the main folder, one at a time ([`FETCHING`]).
fn fetch(repo: &Repo) -> Result<(), String> {
    let _one = FETCHING.lock().unwrap_or_else(|e| e.into_inner());
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(&repo.main);
    cmd.args(["-c", "http.lowSpeedLimit=1", "-c", &format!("http.lowSpeedTime={STALL_SECS}")]);
    // FETCH_HEAD is the user's `git pull`'s: left as it was.
    cmd.args(["fetch", "--quiet", "--no-write-fetch-head", REMOTE]);
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        let alive = STALL_SECS / 4;
        cmd.env("GIT_SSH_COMMAND", format!("ssh -o BatchMode=yes -o ConnectTimeout={STALL_SECS} -o ServerAliveInterval={alive} -o ServerAliveCountMax=4"));
    }
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    let out = cmd.output().map_err(|e| crate::words::tree::git_did_not_start(&e))?;
    if out.status.success() {
        return Ok(());
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let why = err.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(crate::words::tree::git_failed()).to_string();
    tracing::warn!(repo = %repo.main.display(), %why, "worktree: fetch failed; starting from the remote's line as last fetched");
    Err(why)
}

fn has_remote(repo: &Repo) -> bool {
    git(&repo.main, ["remote"]).is_ok_and(|r| r.lines().any(|l| l.trim() == REMOTE))
}

fn commit(dir: &Path, rev: &str) -> Result<String, String> {
    git(dir, ["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
        .map(|c| c.trim().to_string())
        .map_err(|_| crate::words::tree::no_commits().to_string())
}

/// `origin/HEAD` by the branch it names (`origin/main`); the others as they are.
fn named(repo: &Repo, line: &str) -> String {
    let name = git(&repo.main, ["rev-parse", "--abbrev-ref", line]).map(|n| n.trim().to_string());
    name.ok().filter(|n| !n.is_empty() && n != line).unwrap_or_else(|| line.to_string())
}

fn is_ancestor(repo: &Repo, old: &str, new: &str) -> bool {
    git(&repo.main, ["merge-base", "--is-ancestor", old, new]).is_ok()
}

fn short(commit: &str) -> &str {
    commit.get(..8).unwrap_or(commit)
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::git::{repo, tests::{commit as commit_file, repo_at}};
    use super::*;
    use std::path::PathBuf;

    /// A remote, the user's main checkout cloned from it, and the remote
    /// moved on by someone else since: the checkout's `main` and its
    /// `origin/main` both lag one commit. (remote, checkout, the new commit)
    pub fn lagging(name: &str) -> (PathBuf, PathBuf, String) {
        let seed = repo_at(&format!("{name}-seed"));
        let remote = seed.with_extension("git");
        let checkout = seed.with_extension("checkout");
        for d in [&remote, &checkout] {
            let _ = std::fs::remove_dir_all(d);
        }
        let run = |args: &[&str]| assert!(Command::new("git").args(args).output().unwrap().status.success(), "{args:?}");
        run(&["clone", "-q", "--bare", &seed.to_string_lossy(), &remote.to_string_lossy()]);
        run(&["clone", "-q", &remote.to_string_lossy(), &checkout.to_string_lossy()]);
        // Someone else pushes: the seed is their clone now.
        git(&seed, ["remote", "add", REMOTE, &remote.to_string_lossy()]).unwrap();
        commit_file(&seed, "theirs.txt");
        git(&seed, ["push", "-q", REMOTE, "main"]).unwrap();
        let new = git(&seed, ["rev-parse", "HEAD"]).unwrap().trim().to_string();
        std::fs::remove_dir_all(&seed).unwrap();
        (remote, checkout, new)
    }

    fn cleanup(dirs: &[&Path]) {
        for d in dirs {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_task_starts_from_the_fresh_remote_line_though_the_checkout_lags() {
        let (remote, checkout, new) = lagging("start-remote");
        let old = git(&checkout, ["rev-parse", "HEAD"]).unwrap().trim().to_string();
        assert_ne!(old, new);
        let r = repo(&checkout).unwrap().unwrap();
        let s = start(&checkout, &r, Base::Remote).unwrap();
        assert_eq!((s.commit.as_str(), s.from.as_str(), s.stale.as_deref()), (new.as_str(), "origin/main", None));
        assert_eq!(git(&checkout, ["rev-parse", "main"]).unwrap().trim(), old, "the user's main stays where it was");
        cleanup(&[&remote, &checkout]);
    }

    #[test]
    fn a_checkout_only_behind_gives_the_fresh_line_and_one_with_its_own_commits_its_head() {
        let (remote, checkout, new) = lagging("start-head");
        let r = repo(&checkout).unwrap().unwrap();
        assert_eq!(start(&checkout, &r, Base::Head).unwrap().commit, new, "only behind: nothing of it is lost");
        commit_file(&checkout, "mine.txt");
        let mine = git(&checkout, ["rev-parse", "HEAD"]).unwrap().trim().to_string();
        let s = start(&checkout, &r, Base::Head).unwrap();
        assert_eq!((s.commit.as_str(), s.from.as_str()), (mine.as_str(), "HEAD"), "the user's work, as it is");
        cleanup(&[&remote, &checkout]);
    }

    #[test]
    fn a_failed_fetch_starts_from_the_line_as_last_fetched_and_says_why() {
        let (remote, checkout, _) = lagging("start-offline");
        let fetched = git(&checkout, ["rev-parse", "origin/main"]).unwrap().trim().to_string();
        git(&checkout, ["remote", "set-url", REMOTE, "/nonexistent/nova-start.git"]).unwrap();
        let r = repo(&checkout).unwrap().unwrap();
        let s = start(&checkout, &r, Base::Remote).unwrap();
        assert_eq!(s.commit, fetched);
        assert!(s.stale.as_deref().is_some_and(|w| !w.is_empty()), "{s:?}");
        assert!(s.note().contains("failed") && s.note().contains(&s.shown()), "{}", s.note());
        cleanup(&[&remote, &checkout]);
    }

    #[test]
    fn a_worktree_s_own_head_and_a_repository_without_a_remote_start_from_head() {
        let dir = repo_at("start-local");
        let r = repo(&dir).unwrap().unwrap();
        let head = git(&dir, ["rev-parse", "HEAD"]).unwrap().trim().to_string();
        for base in [Base::Head, Base::Remote] {
            assert_eq!(start(&dir, &r, base).unwrap(), Start { commit: head.clone(), from: "HEAD".into(), stale: None });
        }
        cleanup(&[&dir]);
    }
    /// A worktree whose `.git` names its folder relative to itself — as git 2.48+ writes it with
    /// `worktree.useRelativePaths`, the user's own git config — still tells where it started.
    #[test]
    fn a_worktree_with_a_relative_gitdir_tells_its_start() {
        use super::super::git as wt;
        let dir = repo_at("story-relative");
        git(&dir, ["config", "worktree.useRelativePaths", "true"]).unwrap();
        let r = wt::repo(&dir).unwrap().unwrap();
        let t = wt::make(&dir, &r, "s1", Base::Head).unwrap();
        let dot_git = std::fs::read_to_string(t.path.join(".git")).unwrap_or_default();
        let said = told(&t);
        let _ = std::fs::remove_dir_all(&dir);
        // An older git writes it absolute whatever the config says: then this is the test of that.
        assert!(said.as_deref().is_some_and(|s| s.contains("It starts from")), "the start written down is not told; .git = {dot_git:?}");
    }
}
