// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a session's pull request does by itself, as Claude Code's
//! auto-merge and auto-fix: switched on per chat in «PR», it merges the
//! pull request once its checks have passed, and gives the agent a failed
//! check's log, or the new words of a review, to fix without a press.
//!
//! Nothing here runs on a clock. It is asked at each read of the branch
//! ([`super::view`]): after a turn of the agent, after the forge's own wait
//! for the checks ends. Each step is taken once — a check of one commit is
//! given to the agent once, a comment once, a merge tried once per commit
//! — so a fix that does not mend loops nowhere: the next push is a new
//! commit with checks of its own. The switches live while the window does:
//! a chat reopened later starts with them off, as a person left it.

use super::{Bucket, Comment, PrState, PullRequest};
use crate::words::forge as w;
use crate::BrainApp;
use std::collections::HashSet;

/// The most comments of one review given to the agent at once: a review can
/// be dozens; the rest come with the next step.
const MOST_COMMENTS: usize = 20;

/// What to do now about a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Merge it.
    Merge,
    /// Give the agent the failed check of this name.
    Fix(String),
    /// Give the agent these words of review.
    Review(Vec<Comment>),
}

#[derive(Debug, Default)]
pub struct Autopilot {
    /// Sessions whose pull request merges once its checks pass.
    merge: HashSet<u64>,
    /// Sessions whose failed checks and review go to the agent.
    fix: HashSet<u64>,
    /// What was done already: `session/commit/check`, `session/comment`.
    done: HashSet<String>,
}

impl Autopilot {
    pub fn merges(&self, session: Option<u64>) -> bool {
        session.is_some_and(|s| self.merge.contains(&s))
    }

    pub fn fixes(&self, session: Option<u64>) -> bool {
        session.is_some_and(|s| self.fix.contains(&s))
    }

    /// Something goes by itself in `session`: its branch is read after
    /// each turn even with no pane open.
    pub fn on(&self, session: Option<u64>) -> bool {
        self.merges(session) || self.fixes(session)
    }

    pub fn set_merge(&mut self, session: u64, on: bool) {
        if on {
            self.merge.insert(session);
        } else {
            self.merge.remove(&session);
        }
    }

    /// Fixing switched on: what the review said so far was seen by the
    /// person, who chose; only what comes after goes by itself.
    pub fn set_fix(&mut self, session: u64, on: bool, pr: Option<&PullRequest>) {
        if !on {
            self.fix.remove(&session);
            return;
        }
        self.fix.insert(session);
        for c in pr.map_or(&[][..], |p| &p.comments[..]) {
            self.done.insert(comment_key(session, c));
        }
    }

    /// The step for `pr` of `session` now, if any; `ours` is the commit the
    /// work tree is at, `expects` whether checks are still to come to a
    /// pull request without any, `busy` whether the agent is at work.
    pub fn next(&mut self, session: u64, pr: &PullRequest, ours: &str, expects: bool, busy: bool) -> Option<Step> {
        if !matches!(pr.state, PrState::Open | PrState::Draft) {
            return None;
        }
        // Right after a push the forge may still show the commit before.
        let current = ours.is_empty() || pr.commit.is_empty() || pr.commit == ours;
        if self.fix.contains(&session) && !busy && current {
            if let Some(c) = pr.checks.iter().find(|c| c.bucket == Bucket::Fail) {
                if self.done.insert(format!("{session}/{}/{}", pr.commit, c.name)) {
                    return Some(Step::Fix(c.name.clone()));
                }
            }
            let new: Vec<Comment> = pr.comments.iter().filter(|c| !self.done.contains(&comment_key(session, c))).take(MOST_COMMENTS).cloned().collect();
            if !new.is_empty() {
                for c in &new {
                    self.done.insert(comment_key(session, c));
                }
                return Some(Step::Review(new));
            }
        }
        let waited = !pr.checks.is_empty() || !expects;
        if self.merge.contains(&session) && current && waited && pr.can_merge() && self.done.insert(format!("{session}/{}/merge", pr.commit)) {
            return Some(Step::Merge);
        }
        None
    }
}

/// A comment's mark: its page, else who said what.
fn comment_key(session: u64, c: &Comment) -> String {
    if c.link.is_empty() {
        format!("{session}/{}/{}", c.author, c.body)
    } else {
        format!("{session}/{}", c.link)
    }
}

/// The words of review as the agent is given them.
pub fn review_request(comments: &[Comment]) -> String {
    let mut out = w::review_to_agent().to_string();
    for c in comments {
        let at = c.path.as_ref().map_or(String::new(), |p| format!(" `{p}{}`", c.line.map_or(String::new(), |l| format!(":{l}"))));
        out.push_str(&format!("\n\n**{}**{at}\n{}", c.author, c.body.trim()));
    }
    out
}

impl BrainApp {
    /// After a read of `session`'s branch: what goes by itself, now.
    pub(super) fn autopilot_step(&mut self, session: u64) {
        let busy = self.working();
        let Some(shown) = self.forge.shown(Some(session)) else { return };
        let Ok(Some(pr)) = &shown.pr else { return };
        let (pr, ours, expects) = (pr.clone(), shown.repo.commit.clone(), shown.expects_checks);
        match self.forge.autopilot.next(session, &pr, &ours, expects, busy) {
            Some(Step::Merge) => {
                self.forge.note = Some(w::merging_itself().into());
                self.forge_merge();
            }
            Some(Step::Fix(name)) => self.forge_fix(&name),
            Some(Step::Review(comments)) => {
                self.scroll.stick = true;
                let text = review_request(&comments);
                self.say_plain(session, text);
                self.forge.note = Some(w::review_given(comments.len()));
            }
            None => {}
        }
    }

    /// «Влить, когда проверки пройдут» switched.
    pub fn autopilot_merge(&mut self, on: bool) {
        let Some(id) = self.current else { return };
        self.forge.autopilot.set_merge(id, on);
        if on {
            self.autopilot_step(id);
        }
    }

    /// «Чинить проверки и ревью сам» switched.
    pub fn autopilot_fix(&mut self, on: bool) {
        let Some(id) = self.current else { return };
        let pr = self.forge.shown(Some(id)).and_then(|s| s.pr.as_ref().ok()?.clone());
        self.forge.autopilot.set_fix(id, on, pr.as_ref());
        if on {
            self.autopilot_step(id);
        }
    }

    /// «Передать агенту» under the review: its words, whatever the switch.
    pub fn review_to_agent(&mut self) {
        let Some(id) = self.current else { return };
        if self.working() {
            self.forge.note = Some(w::agent_busy().into());
            return;
        }
        let Some(pr) = self.forge.shown(Some(id)).and_then(|s| s.pr.as_ref().ok()?.clone()) else { return };
        if pr.comments.is_empty() {
            return;
        }
        for c in &pr.comments {
            self.forge.autopilot.done.insert(comment_key(id, c));
        }
        let comments: Vec<Comment> = pr.comments.iter().take(MOST_COMMENTS).cloned().collect();
        self.scroll.stick = true;
        self.say_plain(id, review_request(&comments));
        self.forge.note = Some(w::review_given(comments.len()));
    }
}

#[cfg(test)]
mod tests {
    use super::super::Check;
    use super::*;

    fn pr(checks: &[Bucket]) -> PullRequest {
        let checks = checks.iter().enumerate().map(|(i, b)| Check { name: format!("c{i}"), bucket: *b, ..Check::default() }).collect();
        PullRequest { number: 7, commit: "abc".into(), checks, mergeable: "MERGEABLE".into(), ..PullRequest::default() }
    }

    #[test]
    fn it_merges_once_every_check_passed_of_the_commit_pushed() {
        let mut a = Autopilot::default();
        assert_eq!(a.next(1, &pr(&[Bucket::Pass]), "abc", true, false), None, "off: nothing by itself");
        a.set_merge(1, true);
        assert_eq!(a.next(1, &pr(&[Bucket::Pass, Bucket::Pending]), "abc", true, false), None, "a check still runs");
        assert_eq!(a.next(1, &pr(&[Bucket::Pass]), "new", true, false), None, "the forge still shows the commit before");
        assert_eq!(a.next(1, &pr(&[]), "abc", true, false), None, "checks are still to come");
        assert_eq!(a.next(1, &pr(&[Bucket::Pass, Bucket::Fail]), "abc", true, false), None, "a check failed");
        let conflict = PullRequest { mergeable: "CONFLICTING".into(), ..pr(&[Bucket::Pass]) };
        assert_eq!(a.next(1, &conflict, "abc", true, false), None, "a conflict waits for a person");
        let draft = PullRequest { state: PrState::Draft, ..pr(&[Bucket::Pass]) };
        assert_eq!(a.next(1, &draft, "abc", true, false), None, "a draft is not merged");
        assert_eq!(a.next(1, &pr(&[Bucket::Pass, Bucket::Skipping]), "abc", true, false), Some(Step::Merge));
        assert_eq!(a.next(1, &pr(&[Bucket::Pass]), "abc", true, false), None, "tried once per commit");
        assert!(a.next(1, &pr(&[]), "", false, false).is_none(), "same commit: not again");
    }

    #[test]
    fn a_failed_check_and_new_review_go_to_the_agent_once() {
        let mut a = Autopilot::default();
        let mut p = pr(&[Bucket::Fail]);
        p.comments = vec![Comment { author: "ann".into(), body: "old".into(), link: "u1".into(), ..Comment::default() }];
        a.set_fix(1, true, Some(&p));
        assert_eq!(a.next(1, &p, "abc", true, true), None, "the agent is at work");
        assert_eq!(a.next(1, &p, "abc", true, false), Some(Step::Fix("c0".into())));
        assert_eq!(a.next(1, &p, "abc", true, false), None, "the comment there before was seen; the check given once");
        p.comments.push(Comment { author: "bob".into(), body: "rename it".into(), path: Some("a.rs".into()), line: Some(3), link: "u2".into(), ..Comment::default() });
        let Some(Step::Review(c)) = a.next(1, &p, "abc", true, false) else { panic!("the new comment goes") };
        assert_eq!(c.len(), 1);
        assert!(review_request(&c).contains("**bob** `a.rs:3`\nrename it"), "{}", review_request(&c));
        p.commit = "def".into();
        assert_eq!(a.next(1, &p, "def", true, false), Some(Step::Fix("c0".into())), "a new commit's failure is new");
    }
}
