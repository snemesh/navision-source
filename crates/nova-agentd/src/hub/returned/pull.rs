// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a return still stands when it is told (#1339): GitHub's event
//! may come hours late — the runner of `events.yml` takes one job at a time
//! and an install builds meanwhile — and a return may wait for its chat's
//! turn to end. By then the pull request may be merged or closed, have a
//! new head (the chat fixed it) or have lost the label (put back on the
//! train). Such a return wakes nobody.
//!
//! What GitHub says now is asked off the actor ([`super::Owners::pull`]),
//! once before the maker is looked for and again before a return that
//! waited is told. A pull request GitHub does not answer for (no network,
//! GitHub for agents off) is told as before: a late return is better than
//! a lost one.

use nova_agent::{
    github,
    run::{output_within, Waited},
    trigger::GithubEvent,
};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

/// How long one `gh api` for a pull request may take: one request to
/// GitHub's API that answers in a second or two. One that has not in this
/// time means GitHub or the network is down: `gh` is killed and the return
/// is told unchecked, as before this check.
const WAIT: Duration = Duration::from_secs(30);

/// What a return is about, kept with it while it waits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PullRef {
    pub repo: String,
    pub number: u64,
    /// The head the train took off.
    pub sha: String,
    /// The label it was taken off with (`train-red`, `train-conflict`).
    pub label: String,
}

impl PullRef {
    pub fn of(event: &GithubEvent) -> PullRef {
        let label = event.added.clone().unwrap_or_default();
        PullRef { repo: event.repo.clone(), number: event.number, sha: event.sha.clone(), label }
    }
}

/// A pull request as GitHub has it now.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Pull {
    /// Neither merged nor closed.
    pub open: bool,
    pub head: String,
    pub labels: Vec<String>,
}

/// Why a return no longer stands (`None`: it does), for the log.
pub fn stale(was: &PullRef, now: &Pull) -> Option<&'static str> {
    if !now.open {
        return Some("the pull request is merged or closed");
    }
    // Either may be a short sha.
    let same = !was.sha.is_empty() && !now.head.is_empty() && (now.head.starts_with(&was.sha) || was.sha.starts_with(&now.head));
    if !was.sha.is_empty() && !same {
        return Some("the branch has a new head since");
    }
    if !was.label.is_empty() && !now.labels.contains(&was.label) {
        return Some("the label is gone: it is back on the train or taken care of");
    }
    None
}

/// The pull request as `gh api` gives it, logged in as the user chose for
/// agents; `None` when GitHub does not answer.
pub fn ask_github(repo: &str, number: u64) -> Option<Pull> {
    let token = github::for_gh().map_err(|why| tracing::info!(%why, "no GitHub for a returned pull request's state")).ok()?;
    let path = format!("repos/{repo}/pulls/{number}");
    let mut gh = github::gh_in(Path::new("/"), token.as_deref(), &["api", &path]);
    match output_within(&mut gh, WAIT) {
        Ok((true, out)) => parse(&out),
        Ok((false, _)) => {
            tracing::info!(repo, number, "gh did not give a returned pull request's state");
            None
        }
        Err(Waited::Spawn(err)) => {
            tracing::info!(repo, number, %err, "gh did not start for a returned pull request's state");
            None
        }
        Err(Waited::TooLong) => {
            tracing::warn!(repo, number, secs = WAIT.as_secs(), "gh did not answer for a returned pull request's state: told unchecked");
            None
        }
    }
}

/// A pull request of GitHub's REST API.
fn parse(out: &[u8]) -> Option<Pull> {
    #[derive(Deserialize)]
    struct Head {
        #[serde(default)]
        sha: String,
    }
    #[derive(Deserialize)]
    struct Label {
        name: String,
    }
    #[derive(Deserialize)]
    struct Raw {
        state: String,
        #[serde(default)]
        merged: bool,
        head: Head,
        #[serde(default)]
        labels: Vec<Label>,
    }
    let raw: Raw = serde_json::from_slice(out).ok()?;
    let open = raw.state == "open" && !raw.merged;
    Some(Pull { open, head: raw.head.sha, labels: raw.labels.into_iter().map(|l| l.name).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn was() -> PullRef {
        PullRef { repo: "snemesh/navision-source".into(), number: 1287, sha: "7321a89d".into(), label: "train-conflict".into() }
    }

    fn now(open: bool, head: &str, labels: &[&str]) -> Pull {
        Pull { open, head: head.into(), labels: labels.iter().map(|l| l.to_string()).collect() }
    }

    #[test]
    fn a_return_stands_only_while_the_pull_request_is_as_the_train_left_it() {
        assert_eq!(stale(&was(), &now(true, "7321a89d0000", &["train-conflict"])), None, "as left");
        assert!(stale(&was(), &now(false, "7321a89d0000", &["train", "train-conflict"])).is_some(), "merged since (#1287)");
        assert!(stale(&was(), &now(true, "bd5aa7cf0000", &["train-conflict"])).is_some(), "fixed since: a new head");
        assert!(stale(&was(), &now(true, "7321a89d0000", &["train"])).is_some(), "back on the train");
        let old = PullRef { sha: String::new(), label: String::new(), ..was() };
        assert_eq!(stale(&old, &now(true, "x", &[])), None, "nothing known to compare: it stands");
    }

    #[test]
    fn github_s_answer_is_read() {
        let out = br#"{"state":"closed","merged":true,"head":{"sha":"abc","ref":"b"},"labels":[{"name":"train","id":1}],"title":"t"}"#;
        assert_eq!(parse(out), Some(now(false, "abc", &["train"])));
        let out = br#"{"state":"open","merged":false,"head":{"sha":"def"},"labels":[]}"#;
        assert_eq!(parse(out), Some(now(true, "def", &[])));
        assert_eq!(parse(b"not json"), None);
    }
}
