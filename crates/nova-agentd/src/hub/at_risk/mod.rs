// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What archiving a session could lose of its work: the one rule every
//! way to the archive that looks at work asks — the dispatcher's
//! `tidy_project` ([`super::finished_tasks`]) and `close_chat`
//! ([`super::close_done`]).
//!
//! Archiving keeps the conversation; of the work it can only drop what is
//! nowhere else: files nobody committed, commits no remote has, a pull
//! request still open (or closed unmerged — the user's call). So the work
//! is judged where it lies, not by the shape of the folder: every branch
//! the session worked on ([`read`]) — the one its folder is on, the one
//! its worktree was made with, and those its worktree's HEAD went through —
//! each wholly in the default branch, or pushed with its pull request
//! merged or none, loses nothing. A folder deleted since, the project's
//! own checkout shared with others, a worktree switched to another branch
//! are no risk in themselves (#1254: 45 finished chats were held for
//! them): what is in them is.

pub(super) mod read;

use nova_agent::work::{Pull, PullState};

/// A session's work as git and GitHub tell it ([`read::read`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Found {
    pub place: Place,
    /// Changed or untracked files in its folder.
    pub changed: usize,
    /// The default branch its work is compared with («origin/main», or the
    /// main checkout's branch when there is no remote); empty: none known.
    pub main: String,
    /// The repository has a remote: an unpushed commit is on this machine only.
    pub has_remote: bool,
    pub branches: Vec<Branch>,
    /// Why the pull requests are not known (GitHub off, no network); empty
    /// when they were asked or not needed.
    pub pulls_unknown: String,
}

/// Where a session's folder is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Place {
    /// It no longer exists: nothing uncommitted is left in it.
    Gone,
    /// Not in git: archiving changes no file.
    #[default]
    OutsideGit,
    /// A worktree the service made for it, which its close removes;
    /// `shared`: a session outside its tree is at work in it now.
    Own { shared: bool },
    /// A checkout not its own (the project's folder, another tool's
    /// worktree): its close leaves it as it is.
    Theirs,
}

/// One branch the session worked on.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Branch {
    /// Its name; «HEAD» for a detached HEAD.
    pub name: String,
    /// Its commits [`Found::main`] has not (none made before its worktree's start).
    pub left: usize,
    /// Commits made on it since its worktree's start; `None`: no start known.
    pub made: Option<usize>,
    /// Its commits neither a remote nor the default branch has.
    pub unpushed: usize,
    /// Its pull request, the latest; asked only when its work is pushed and not merged.
    pub pull: Option<Pull>,
}

/// What archiving would lose, or might.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Risk {
    Uncommitted { files: usize },
    /// A session outside its tree is at work in its own worktree now.
    Shared,
    /// `commits` of `branch` are on this machine only.
    Unpushed { branch: String, commits: usize },
    PullOpen { branch: String, number: u32 },
    PullClosed { branch: String, number: u32 },
    /// `commits` of `branch` are pushed but not merged, and whether a pull
    /// request holds them is unknown (`why`).
    PullsUnknown { branch: String, commits: usize, why: String },
}

/// Why archiving loses nothing, the strongest reason first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Safe {
    NoGit,
    /// The folder is gone and no branch of it was found.
    Gone,
    /// No commit made, nothing changed.
    NoWork,
    /// `branch` (the first with commits) and every other is wholly in `into`.
    Merged { branch: String, into: String },
    PullMerged { branch: String, number: u32 },
    /// Pushed, with no pull request.
    Pushed { branch: String },
}

impl Found {
    /// Everything archiving would lose or might, in the order a person
    /// reads it: the folder first, then each branch.
    pub fn risks(&self) -> Vec<Risk> {
        let mut risks = Vec::new();
        if self.changed > 0 {
            risks.push(Risk::Uncommitted { files: self.changed });
        }
        if self.place == (Place::Own { shared: true }) {
            risks.push(Risk::Shared);
        }
        risks.extend(self.branches.iter().filter_map(|b| self.risk_of(b)));
        risks
    }

    /// Why archiving loses nothing; meaningful when [`Found::risks`] is empty.
    pub fn safe(&self) -> Safe {
        match self.place {
            Place::OutsideGit => return Safe::NoGit,
            Place::Gone if self.branches.is_empty() => return Safe::Gone,
            _ => {}
        }
        let with_work = |b: &&Branch| b.left > 0;
        if let Some(b) = self.branches.iter().find(|b| matches!(&b.pull, Some(p) if p.state == PullState::Merged) && b.left > 0) {
            let number = b.pull.as_ref().map_or(0, |p| p.number);
            return Safe::PullMerged { branch: b.name.clone(), number };
        }
        if let Some(b) = self.branches.iter().find(with_work) {
            return Safe::Pushed { branch: b.name.clone() };
        }
        match self.branches.iter().find(|b| b.made != Some(0)) {
            Some(b) => Safe::Merged { branch: b.name.clone(), into: self.main.clone() },
            None => Safe::NoWork,
        }
    }

    /// What `b` would lose: nothing when its work is in the default branch
    /// or its merged pull request, or pushed with none.
    fn risk_of(&self, b: &Branch) -> Option<Risk> {
        if b.left == 0 {
            return None;
        }
        if b.unpushed > 0 {
            return Some(Risk::Unpushed { branch: b.name.clone(), commits: b.unpushed });
        }
        let branch = b.name.clone();
        match &b.pull {
            Some(p) => match p.state {
                PullState::Merged => None,
                PullState::Open => Some(Risk::PullOpen { branch, number: p.number }),
                PullState::Closed => Some(Risk::PullClosed { branch, number: p.number }),
            },
            None if self.pulls_unknown.is_empty() => None,
            None => Some(Risk::PullsUnknown { branch, commits: b.left, why: self.pulls_unknown.clone() }),
        }
    }
}

#[cfg(test)]
mod tests;
