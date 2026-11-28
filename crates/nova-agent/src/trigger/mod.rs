// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Runs by a GitHub event: a repeating task ([`crate::repeat`]) whose
//! schedule is [`crate::repeat::Every::Event`] runs when GitHub says so —
//! CI failed on the default branch, a pull request opened, an issue got the
//! label `bug` — instead of by the clock. Which events a task waits for are
//! its [`Trigger`]s; an event is a [`GithubEvent`], read from GitHub's
//! payload by [`payload::parse`] where the event is delivered (a step on
//! build-node's own runner, `nova-ctl agent event`), so only what a run is
//! told travels to the service. Each event has a key ([`GithubEvent::key`]):
//! a task runs once per key, however often GitHub delivers it. Everything
//! from GitHub is text anyone on GitHub may have written: a run is told it
//! framed as untrusted data ([`fn@framed`]).
//!
//! The idea and the framing follow T3 Code's webhook tasks
//! (`apps/server/src/scheduledTasks`, MIT); this is written anew for
//! NovaOS's runner, with typed triggers instead of filter paths.

mod framed;
pub mod payload;
pub mod repo;

pub use framed::{frame_id, framed};

use crate::words::events as w;
use serde::{Deserialize, Serialize};

/// The longest a pull request's or an issue's text goes to a run: the
/// gist of it. A local model reads every word, and the run can read the
/// rest itself (`gh pr view`).
pub const BODY_CHARS: usize = 2000;
/// A title is cut to this many letters.
pub const TITLE_CHARS: usize = 200;
/// The labels the merge train (`docs/TRAIN.md`) puts on a pull request it
/// takes off: red twice on it, and not merging with main and the batch.
/// Such a label goes back to whoever made the pull request ([`Kind::PullReturned`]).
pub const RETURN_LABELS: [&str; 2] = ["train-red", "train-conflict"];

/// What a task waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum Trigger {
    /// CI failed on a push to the repository's default branch.
    CiFailed,
    /// A pull request opened, reopened or made ready for review.
    PullOpened,
    /// An issue opened with `label`, or given it later; with `None`, any
    /// issue opened.
    Issue {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// One a newer build knows: it waits for nothing here.
    #[serde(other)]
    Unknown,
}

/// What happened on GitHub.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    CiFailed,
    PullOpened,
    Issue,
    /// The merge train took a pull request off ([`RETURN_LABELS`], the label
    /// in [`GithubEvent::added`]): no repeating task waits for it, the chat
    /// that made the pull request is told (`nova-agentd`'s `hub/returned`).
    PullReturned,
    /// One a newer build knows.
    #[default]
    #[serde(other)]
    Other,
}

/// An event of a repository, as much of it as a run is told.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GithubEvent {
    pub kind: Kind,
    /// «owner/name».
    pub repo: String,
    /// CI: the run's id; a pull request or an issue: its number.
    pub number: u64,
    /// CI: the run's attempt (a run started again fails anew).
    #[serde(default)]
    pub attempt: u32,
    /// CI: the commit's first line; a pull request or an issue: its title.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    /// Who pushed the commit or opened it (a GitHub login).
    #[serde(default)]
    pub author: String,
    /// CI: the branch it ran on; a pull request: its own branch.
    #[serde(default)]
    pub branch: String,
    /// CI: the commit.
    #[serde(default)]
    pub sha: String,
    /// CI: the workflow's name.
    #[serde(default)]
    pub workflow: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// An issue given a label later: that label (`None`: opened).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<String>,
    /// A pull request's or an issue's text, cut to [`BODY_CHARS`].
    #[serde(default)]
    pub body: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// A pull request: when it was opened, unix ms (0: unknown). Who made it
    /// wrote its link no earlier.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub opened: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl Trigger {
    /// Whether `event` is one this waits for.
    pub fn accepts(&self, event: &GithubEvent) -> bool {
        match (self, event.kind) {
            (Trigger::CiFailed, Kind::CiFailed) | (Trigger::PullOpened, Kind::PullOpened) => true,
            (Trigger::Issue { label: None }, Kind::Issue) => event.added.is_none(),
            (Trigger::Issue { label: Some(label) }, Kind::Issue) => {
                let has = event.labels.iter().any(|l| l.eq_ignore_ascii_case(label));
                // Given another label later: not this one's moment.
                has && event.added.as_deref().is_none_or(|a| a.eq_ignore_ascii_case(label))
            }
            _ => false,
        }
    }

    /// In words: «Упал CI на main».
    pub fn said(&self) -> String {
        match self {
            Trigger::CiFailed => w::ci_failed().into(),
            Trigger::PullOpened => w::pull_opened().into(),
            Trigger::Issue { label: Some(label) } => w::issue_labeled(label),
            Trigger::Issue { label: None } => w::issue_opened().into(),
            Trigger::Unknown => w::unknown().into(),
        }
    }
}

impl GithubEvent {
    /// What makes this event this one: a task runs once per key. A pull
    /// request or an issue is one run however it is reopened or labelled;
    /// a CI run, once per attempt.
    pub fn key(&self) -> String {
        match self.kind {
            Kind::CiFailed => format!("ci:{}:{}", self.number, self.attempt),
            Kind::PullOpened => format!("pr:{}", self.number),
            Kind::Issue => format!("issue:{}", self.number),
            // Taken off again after a fix is another return: its commit is another.
            Kind::PullReturned => format!("returned:{}:{}:{}", self.number, self.sha, self.added.as_deref().unwrap_or_default()),
            Kind::Other => format!("other:{}", self.number),
        }
    }

    /// Events waiting with the same group are one: the latest stays. CI that
    /// failed again before its task got to it is told only the latest failure.
    pub fn group(&self) -> String {
        match self.kind {
            Kind::CiFailed => format!("ci:{}", self.workflow),
            _ => self.key(),
        }
    }

    /// Whether the train took the pull request off for a conflict, not for red checks.
    pub fn conflict(&self) -> bool {
        self.added.as_deref() == Some(RETURN_LABELS[1])
    }

    /// Short, for a run's mark: «упал CI», «PR #812», «issue #820».
    pub fn said(&self) -> String {
        match self.kind {
            Kind::CiFailed => w::ci_short().into(),
            Kind::PullOpened | Kind::PullReturned => format!("PR #{}", self.number),
            Kind::Issue => format!("issue #{}", self.number),
            Kind::Other => w::unknown().to_lowercase(),
        }
    }
}

/// `text` cut by letters (never inside one) to `max`.
pub(crate) fn cut(text: &str, max: usize) -> String {
    let mut out: String = text.chars().take(max).collect();
    if text.chars().nth(max).is_some() {
        out.pop();
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issue(labels: &[&str], added: Option<&str>) -> GithubEvent {
        GithubEvent { kind: Kind::Issue, number: 820, labels: labels.iter().map(|l| l.to_string()).collect(), added: added.map(Into::into), ..Default::default() }
    }

    #[test]
    fn a_bug_trigger_takes_an_issue_opened_or_labelled_bug_and_nothing_else() {
        let bug = Trigger::Issue { label: Some("bug".into()) };
        assert!(bug.accepts(&issue(&["bug"], None)), "opened with it");
        assert!(bug.accepts(&issue(&["Bug", "ui"], Some("bug"))), "given it later");
        assert!(!bug.accepts(&issue(&["bug", "ui"], Some("ui"))), "another label added to a bug");
        assert!(!bug.accepts(&issue(&["ui"], None)));
        let any = Trigger::Issue { label: None };
        assert!(any.accepts(&issue(&[], None)) && !any.accepts(&issue(&["x"], Some("x"))), "any new issue, once");
        let pr = GithubEvent { kind: Kind::PullOpened, number: 812, ..Default::default() };
        assert!(Trigger::PullOpened.accepts(&pr) && !Trigger::CiFailed.accepts(&pr) && !bug.accepts(&pr));
        assert!(!Trigger::Unknown.accepts(&pr));
    }

    #[test]
    fn an_event_is_one_run_per_key_and_failures_of_one_workflow_are_one_group() {
        let ci = |number, attempt| GithubEvent { kind: Kind::CiFailed, number, attempt, workflow: "CI".into(), ..Default::default() };
        assert_ne!(ci(5, 1).key(), ci(5, 2).key(), "a run started again fails anew");
        assert_eq!(ci(5, 1).group(), ci(6, 1).group(), "the latest failure stands for the others");
        let pr = GithubEvent { kind: Kind::PullOpened, number: 812, ..Default::default() };
        assert_eq!((pr.key(), pr.said()), ("pr:812".to_string(), "PR #812".to_string()));
    }

    #[test]
    fn triggers_read_by_an_older_build_and_written_by_this_one() {
        let on = vec![Trigger::CiFailed, Trigger::Issue { label: Some("bug".into()) }, Trigger::Issue { label: None }];
        let json = serde_json::to_string(&on).unwrap();
        assert_eq!(json, r#"[{"on":"ci_failed"},{"on":"issue","label":"bug"},{"on":"issue"}]"#);
        assert_eq!(serde_json::from_str::<Vec<Trigger>>(&json).unwrap(), on);
        assert_eq!(serde_json::from_str::<Trigger>(r#"{"on":"release"}"#).unwrap(), Trigger::Unknown, "a newer one");
        let event: GithubEvent = serde_json::from_str(r#"{"kind":"deploy","repo":"a/b","number":1}"#).unwrap();
        assert_eq!(event.kind, Kind::Other);
    }

    #[test]
    fn a_pull_returned_is_no_repeat_s_and_each_return_is_one_key() {
        let back = |sha: &str, label: &str| GithubEvent { kind: Kind::PullReturned, number: 975, sha: sha.into(), added: Some(label.into()), ..Default::default() };
        let red = back("abc", "train-red");
        for t in [Trigger::PullOpened, Trigger::CiFailed, Trigger::Issue { label: None }, Trigger::Issue { label: Some("train-red".into()) }] {
            assert!(!t.accepts(&red), "{t:?}");
        }
        assert_eq!(red.key(), "returned:975:abc:train-red");
        assert_eq!(red.key(), back("abc", "train-red").key(), "delivered again");
        assert_ne!(red.key(), back("def", "train-red").key(), "fixed and taken off again");
        assert!(!red.conflict() && back("abc", "train-conflict").conflict());
        assert_eq!(red.said(), "PR #975");
    }

    #[test]
    fn text_is_cut_by_letters() {
        assert_eq!(cut("жжжж", 4), "жжжж");
        assert_eq!(cut("жжжжж", 4), "жжж…");
    }
}
