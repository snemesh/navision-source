// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The session's branch on its way out, as Claude Code's diff pane shows
//! it: a commit, a push, a pull request, its checks and its review.
//!
//! Two contracts, each an adapter beside it. [`Vcs`] is the work tree —
//! [`git::Git`] now; jj or hg would be another. [`ForgeProvider`] is where
//! the branch is reviewed — [`github::GitHub`] through the user's `gh`, its
//! sign-in and its host; GitLab (`glab`) or Gitea (`tea`) would be another
//! adapter and a row in [`Tools::standard`]. Every call may block (they are
//! processes that go to the network): they run on a thread of their own
//! ([`view`]), never the window's, and none has a timeout — a push of a big
//! branch on a slow line takes what it takes, the pane says what it is
//! doing meanwhile, and a call that fails says why in words with a button
//! to try again.
//!
//! What a commit or a pull request says is the session's agent's to write:
//! it knows why it changed what it changed ([`ask`]). Nothing is committed,
//! pushed or opened until the user presses its button.

pub mod ask;
pub mod autopilot;
pub mod author;
pub mod git;
pub mod github;
mod view;
mod appear;
mod watch;

pub use view::{Asked, Forge, Op, Shown};

use crate::words::forge as w;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The work tree of a session.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Repo {
    pub root: PathBuf,
    /// The branch checked out; a short commit id when detached.
    pub branch: String,
    pub detached: bool,
    /// The branch work goes into (`main`), if known.
    pub base: Option<String>,
    /// Files changed, staged or new: what a commit would take.
    pub dirty: usize,
    /// Commits on the branch that its base does not have.
    pub ahead: u32,
    /// Commits its upstream does not have yet; `None`: never pushed.
    pub unpushed: Option<u32>,
    /// It has a remote to push to (`origin`).
    pub remote: bool,
    /// The commit checked out, whole; empty before the first commit.
    pub commit: String,
}

impl Repo {
    /// Work happens on the base branch itself (or detached): a pull request
    /// needs a branch of its own first.
    pub fn on_base(&self) -> bool {
        self.detached || self.base.as_deref() == Some(self.branch.as_str())
    }
}

/// A pull request's state, as the forge has it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PrState {
    #[default]
    Open,
    /// Open, not ready for review yet.
    Draft,
    Merged,
    /// Closed without merging.
    Closed,
}

impl PrState {
    /// As the pane says it.
    pub fn word(&self) -> &'static str {
        match self {
            PrState::Open => w::open(),
            PrState::Draft => w::draft(),
            PrState::Merged => w::merged(),
            PrState::Closed => w::closed(),
        }
    }
}

/// Where a check stands; `gh pr checks`' own buckets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Bucket {
    Pass,
    Fail,
    #[default]
    Pending,
    Skipping,
    Cancel,
}

/// A check of the pull request: a CI job or a status.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Check {
    pub name: String,
    /// The workflow it belongs to (`CI`), if the forge says.
    pub workflow: String,
    pub bucket: Bucket,
    /// Its page on the forge.
    pub link: String,
    pub description: String,
}

/// A word of review: a comment on the pull request, a review, or a comment
/// on a line of its diff.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Comment {
    pub author: String,
    pub body: String,
    /// `APPROVED`, `CHANGES_REQUESTED`… for a review; empty for a comment.
    pub verdict: String,
    /// The file and line of a comment on the diff.
    pub path: Option<String>,
    pub line: Option<u32>,
    pub link: String,
}

/// A pull request of the session's branch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PullRequest {
    pub number: u64,
    pub title: String,
    pub state: PrState,
    pub url: String,
    pub head: String,
    /// The commit the pull request is at on the forge, whole; empty when
    /// the forge does not say. Right after a push it may still be the one
    /// before ([`appear`]).
    pub commit: String,
    pub base: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `REVIEW_REQUIRED`, or empty.
    pub review: String,
    pub checks: Vec<Check>,
    pub comments: Vec<Comment>,
    /// `MERGEABLE`, `CONFLICTING`, or `UNKNOWN` while the forge works it out.
    pub mergeable: String,
}

impl PullRequest {
    /// Some check has not ended.
    pub fn pending(&self) -> bool {
        self.checks.iter().any(|c| c.bucket == Bucket::Pending)
    }

    /// Open, ready, every check ended and none failed, nothing asked to
    /// change, no conflict: «Влить» may go. A pull request with no checks
    /// at all may go too: nothing is waited for.
    pub fn can_merge(&self) -> bool {
        self.state == PrState::Open && !self.pending() && self.count(Bucket::Fail) == 0 && self.review != "CHANGES_REQUESTED" && self.mergeable != "CONFLICTING"
    }

    /// How many checks are in `bucket`.
    pub fn count(&self, bucket: Bucket) -> usize {
        self.checks.iter().filter(|c| c.bucket == bucket).count()
    }
}

/// What a new pull request says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PrDraft {
    pub title: String,
    pub body: String,
    /// The branch it is opened from; on the base branch it is made first.
    pub branch: String,
    pub base: String,
}

/// Why a call did not do what it was asked: said to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The folder is not in a repository.
    NotHere,
    /// The program is not installed: its name.
    NoTool(String),
    /// The forge's CLI is not signed in.
    NotSignedIn(String),
    /// The network is not there: what the program said.
    Offline(String),
    /// git does not know who commits: the pane asks ([`author`]).
    NoAuthor,
    /// What the program said when it failed.
    Failed(String),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Fault::NotHere => f.write_str(w::not_a_repo()),
            Fault::NoTool(tool) => f.write_str(&w::no_tool(tool)),
            Fault::NotSignedIn(tool) => f.write_str(&w::not_signed_in(tool)),
            Fault::Offline(said) => f.write_str(&w::offline(said)),
            Fault::NoAuthor => f.write_str(w::no_author()),
            Fault::Failed(said) => write!(f, "{said}"),
        }
    }
}

impl Fault {
    /// A program that failed with `stderr`: offline, not signed in, or as it said.
    pub(crate) fn from_stderr(tool: &str, stderr: &[u8]) -> Fault {
        let said = String::from_utf8_lossy(stderr);
        let said = said.trim();
        let low = said.to_ascii_lowercase();
        const OFFLINE: [&str; 7] = ["could not resolve host", "network is unreachable", "no route to host", "connection refused", "connection timed out", "dial tcp", "temporary failure in name resolution"];
        if OFFLINE.iter().any(|w| low.contains(w)) {
            return Fault::Offline(first_line(said));
        }
        // gh names `gh auth login` here too, though it is signed in.
        if low.contains("none of the git remotes") {
            return Fault::Failed(w::no_forge(tool));
        }
        if low.contains("auth login") || low.contains("not logged in") {
            return Fault::NotSignedIn(tool.to_string());
        }
        // git's words when neither the config nor the system names who commits.
        if tool == "git" && (low.contains("please tell me who you are") || low.contains("empty ident name") || low.contains("unable to auto-detect email")) {
            return Fault::NoAuthor;
        }
        if low.contains("not a git repository") {
            return Fault::NotHere;
        }
        Fault::Failed(if said.is_empty() { w::tool_failed(tool) } else { said.to_string() })
    }

    /// A program that could not be started.
    pub(crate) fn from_spawn(tool: &str, err: &std::io::Error) -> Fault {
        if err.kind() == std::io::ErrorKind::NotFound {
            Fault::NoTool(tool.to_string())
        } else {
            Fault::Failed(format!("{tool}: {err}"))
        }
    }
}

fn first_line(s: &str) -> String {
    s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or(s).to_string()
}

/// The work tree: what a session's branch is, and what changes it.
pub trait Vcs: Send + Sync {
    /// The repository at `dir` and where its branch stands.
    fn repo(&self, dir: &Path) -> Result<Repo, Fault>;
    /// Commit every change of the work tree with `message`; the commit's short id.
    fn commit(&self, root: &Path, message: &str) -> Result<String, Fault>;
    /// Make the branch `name` here and go on it (the changes come along).
    fn branch(&self, root: &Path, name: &str) -> Result<(), Fault>;
    /// Push `branch` to its remote, setting it as its upstream.
    fn push(&self, root: &Path, branch: &str) -> Result<(), Fault>;
    /// Who commits here as the config says (a half may be empty).
    fn author(&self, _root: &Path) -> author::Author {
        author::Author::default()
    }
    /// Write who commits, here or for every repository of the user.
    fn set_author(&self, _root: &Path, _author: &author::Author, _scope: author::Scope) -> Result<(), Fault> {
        Err(Fault::Failed(w::author_not_here().into()))
    }
}

/// Where a branch is reviewed: its pull request, the checks on it.
pub trait ForgeProvider: Send + Sync {
    /// Its name, for the pane («GitHub»).
    fn name(&self) -> &'static str;
    /// The pull request of `branch`, if there is one.
    fn find(&self, root: &Path, branch: &str) -> Result<Option<PullRequest>, Fault>;
    /// Open a pull request.
    fn create(&self, root: &Path, draft: &PrDraft) -> Result<(), Fault>;
    /// The log of the failed steps of `check`, its end last.
    fn failed_log(&self, root: &Path, check: &Check) -> Result<String, Fault>;
    /// The command a user runs to read the same log, for the agent.
    fn log_command(&self, check: &Check) -> Option<String>;
    /// A process that lives until the checks of pull request `number` end;
    /// `None`: the forge cannot say, read again by hand.
    fn watch(&self, root: &Path, number: u64) -> Option<std::process::Command>;
    /// The repository at `root` declares checks that run on a push or a
    /// pull request, so a pull request without any has them still to come
    /// ([`appear`]). Reads the work tree: called off the window's thread.
    fn expects_checks(&self, _root: &Path) -> bool {
        false
    }

    /// Merge pull request `number` the way the repository takes it.
    fn merge(&self, _root: &Path, _number: u64) -> Result<(), Fault> {
        Err(Fault::Failed(w::cannot_merge_here().into()))
    }

    /// Mark the draft pull request `number` ready for review.
    fn ready(&self, _root: &Path, _number: u64) -> Result<(), Fault> {
        Err(Fault::Failed(w::cannot_merge_here().into()))
    }

    /// Who is signed in, as a commit's author; `None`: not known.
    fn who(&self, _root: &Path) -> Option<author::Author> {
        None
    }
}

/// The work tree's adapter and the forge's.
#[derive(Clone)]
pub struct Tools {
    pub vcs: Arc<dyn Vcs>,
    pub forge: Arc<dyn ForgeProvider>,
}

impl Tools {
    /// git, and GitHub through `gh`.
    pub fn standard() -> Tools {
        Tools { vcs: Arc::new(git::Git::default()), forge: Arc::new(github::GitHub::default()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faults_say_what_to_do() {
        assert_eq!(Fault::from_stderr("git", b"fatal: unable to access 'https://github.com/x/y/': Could not resolve host: github.com\n"), Fault::Offline("fatal: unable to access 'https://github.com/x/y/': Could not resolve host: github.com".into()));
        assert_eq!(Fault::from_stderr("gh", b"To get started with GitHub CLI, please run:  gh auth login\n"), Fault::NotSignedIn("gh".into()));
        assert_eq!(Fault::from_stderr("git", b"fatal: not a git repository (or any parent)"), Fault::NotHere);
        let foreign = b"none of the git remotes configured for this repository point to a known GitHub host. To tell gh about a new GitHub host, please use `gh auth login`";
        assert!(matches!(Fault::from_stderr("gh", foreign), Fault::Failed(s) if s.contains("PR открыть негде")), "a remote not on GitHub is not «not signed in»");
        assert_eq!(Fault::from_stderr("git", b""), Fault::Failed("git завершился с ошибкой".into()));
        let nobody = b"Author identity unknown\n\n*** Please tell me who you are.\n\nRun\n\n  git config --global user.email \"you@example.com\"\n\nfatal: unable to auto-detect email address (got 'u@host.(none)')\n";
        assert_eq!(Fault::from_stderr("git", nobody), Fault::NoAuthor);
        assert_eq!(Fault::from_stderr("git", b"fatal: empty ident name (for <u@h>) not allowed"), Fault::NoAuthor);
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        assert!(Fault::from_spawn("gh", &missing).to_string().contains("apt install gh"));
    }

    #[test]
    fn a_branch_of_its_own_or_the_base() {
        let r = Repo { branch: "main".into(), base: Some("main".into()), ..Repo::default() };
        assert!(r.on_base());
        assert!(!Repo { branch: "sn/x".into(), ..r.clone() }.on_base());
        assert!(Repo { branch: "1a2b3c".into(), detached: true, ..r }.on_base());
    }
}
