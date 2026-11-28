// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A project's finished sessions, which «Архивировать завершённые» closes
//! together ([`Request::Finished`], `docs/brain-ui/sessions.md`).
//!
//! [`Request::Finished`]: crate::wire::Request::Finished

use serde::{Deserialize, Serialize};

/// A finished session of a project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub id: u64,
    /// When its ancestor is in the same offer, archive and restore them together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<u64>,
    #[serde(default)]
    pub title: String,
    /// What closing it frees: its worktree and the build in it.
    #[serde(default)]
    pub bytes: u64,
}

/// A finished task of a project's dispatcher, looked into for whether
/// archiving it loses nothing ([`Request::FinishedTasks`]): the
/// dispatcher, its project's orchestrator, archives only the safe ones.
///
/// [`Request::FinishedTasks`]: crate::wire::Request::FinishedTasks
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checked {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    /// What archiving it frees (its worktree and the build in it), when safe.
    #[serde(default)]
    pub bytes: u64,
    pub verdict: Verdict,
}

/// Whether a finished task's work is safe to archive, and why. Nothing is
/// fetched: «pushed» and «merged» are as the repository last heard of its
/// remotes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Verdict {
    /// Its worktree holds no work: nothing changed, no commit.
    NoWork,
    /// Its branch is wholly in the default branch `into` (`origin/main`).
    Merged { branch: String, into: String },
    /// It worked in a folder outside git: archiving changes no file.
    NoGit,
    /// Its folder is gone and no branch named after it holds work outside
    /// the default branch: nothing is left to lose (#1254).
    Gone { folder: String },
    /// `branch`'s work is not in the default branch, but its pull request
    /// `number` is merged (by squash or rebase).
    PullMerged { branch: String, number: u32 },
    /// `branch` is pushed and has no pull request: its work is on the remote.
    Pushed { branch: String },
    /// The user has its chat open.
    Open,
    /// It runs again on a schedule or on events.
    Repeats,
    /// A subscription's limit stopped it; it goes on by itself.
    WillResume,
    /// `files` changed or new files nobody committed.
    Uncommitted { files: usize },
    /// `commits` of `branch` no remote has.
    Unpushed { branch: String, commits: usize },
    /// `branch` is pushed but not in the default branch `into` (the
    /// repository has no default branch: `into` is empty), and whether it
    /// has a pull request is unknown.
    Unmerged { branch: String, into: String },
    /// `branch`'s pull request `number` is open, not merged yet.
    PullOpen { branch: String, number: u32 },
    /// `branch`'s pull request `number` was closed without merging:
    /// whether that work is dropped is the user's call.
    PullClosed { branch: String, number: u32 },
    /// Its recorded project goal awaits acceptance.
    OpenGoal,
    /// A descendant cannot go with this task.
    Subtask { id: u64 },
    /// Another open session works in its worktree too.
    Shared,
    /// It works in a git folder that is not a worktree of its own: its work
    /// cannot be told from others'. An older service's word: this one
    /// judges such a folder by what is in it (#1254).
    NotIsolated { folder: String },
    /// git could not tell, in words.
    Unclear { why: String },
    /// A reason a newer service gives: held.
    #[serde(other)]
    Unknown,
}

impl Verdict {
    /// Whether archiving the task loses no work.
    pub fn safe(&self) -> bool {
        matches!(self, Verdict::NoWork | Verdict::Merged { .. } | Verdict::NoGit | Verdict::Gone { .. } | Verdict::PullMerged { .. } | Verdict::Pushed { .. })
    }
}

/// Whether a session's work is done, so that archiving it loses nothing
/// and cuts nothing short ([`Request::CloseDone`]): what holds it, in
/// words for the model, and what was found.
///
/// [`Request::CloseDone`]: crate::wire::Request::CloseDone
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoneCheck {
    pub id: u64,
    /// Nothing holds it: it may go.
    #[serde(default)]
    pub done: bool,
    /// Why it may not go now: work under way, a question, files not
    /// committed, commits not pushed, a pull request not merged.
    #[serde(default)]
    pub holds: Vec<String>,
    /// What was found of its work: its branch, its pull request merged.
    #[serde(default)]
    pub facts: Vec<String>,
}

/// What «Проверить и закрыть» found and did ([`Request::CloseCheck`]).
///
/// [`Request::CloseCheck`]: crate::wire::Request::CloseCheck
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closing {
    pub id: u64,
    /// The chat went to the archive with its tree.
    #[serde(default)]
    pub archived: bool,
    /// The subtask told to finish what is missing, or say why it cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtask: Option<u64>,
    /// What keeps it from the archive, in the user's language.
    #[serde(default)]
    pub missing: Vec<String>,
    /// What was found: merged, installed, checked live.
    #[serde(default)]
    pub facts: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_work_that_is_nowhere_to_lose_is_safe_and_a_newer_reason_is_held() {
        let merged = Verdict::Merged { branch: "nova/s1".into(), into: "origin/main".into() };
        assert!(Verdict::NoWork.safe() && merged.safe() && Verdict::NoGit.safe());
        assert!(Verdict::Gone { folder: "/p".into() }.safe() && Verdict::PullMerged { branch: "b".into(), number: 7 }.safe());
        assert!(Verdict::Pushed { branch: "b".into() }.safe());
        assert!(!Verdict::PullOpen { branch: "b".into(), number: 7 }.safe() && !Verdict::PullClosed { branch: "b".into(), number: 7 }.safe());
        for held in [Verdict::Open, Verdict::Repeats, Verdict::WillResume, Verdict::Uncommitted { files: 2 }, Verdict::Unpushed { branch: "b".into(), commits: 1 }, Verdict::Unmerged { branch: "b".into(), into: "origin/main".into() }, Verdict::Shared, Verdict::Unknown] {
            assert!(!held.safe(), "{held:?}");
        }
        let c = Checked { id: 5, title: "t".into(), bytes: 0, verdict: merged };
        assert_eq!(serde_json::from_str::<Checked>(&serde_json::to_string(&c).unwrap()).unwrap(), c);
        let newer: Checked = serde_json::from_str(r#"{"id":5,"verdict":{"kind":"needs_build","what":"x"}}"#).unwrap();
        assert_eq!(newer.verdict, Verdict::Unknown);
        let check = DoneCheck { id: 7, done: false, holds: vec!["2 files not committed".into()], facts: vec![] };
        assert_eq!(serde_json::from_str::<DoneCheck>(&serde_json::to_string(&check).unwrap()).unwrap(), check);
        assert_eq!(serde_json::from_str::<DoneCheck>(r#"{"id":7}"#).unwrap(), DoneCheck { id: 7, ..DoneCheck::default() });
    }
}
