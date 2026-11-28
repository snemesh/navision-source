// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where a project's work stands in git and on GitHub, for the
//! dispatcher's project status ([`Request::Work`], «Статус проекта» in the
//! Помощник): of each open session its branch, the files it has not
//! committed, the commits the main branch has not, what no remote has, its
//! pull request (open, merged, in the merge train) and whether closing it
//! loses nothing. `nova-agentd` reads git on a thread of its own; the pull
//! requests come from a [`PullSource`], whose [`Gh`] asks `gh` with the
//! GitHub the user chose for agents and may wait on the network.
//!
//! Nothing is fetched: what git says of the main branch and the remotes is
//! as the repository last heard of them, and the pull requests say what
//! GitHub knows now.
//!
//! [`Request::Work`]: crate::wire::Request::Work

use crate::github;
use crate::run::{output_within, Waited};
use crate::words::hunt as w;
use serde::{Deserialize, Serialize};
use std::{io, path::Path, time::Duration};

/// The latest pull requests asked for: a few days of a busy repository
/// (NovaOS opens dozens a day). A branch whose request is older is told
/// as having none among them.
pub const PULLS_MAX: usize = 200;

/// How long one `gh pr list` may take. It is one request to GitHub's API
/// and answers in a second or two; one that has not answered in this time
/// means GitHub or the network is down, and the status comes without pull
/// requests (saying why) rather than waiting for them. `gh` is killed.
const WAIT: Duration = Duration::from_secs(30);

/// The work of one open session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Work {
    pub id: u64,
    /// What git says of its folder; `None`: not in git, or git could not
    /// tell ([`Work::why`]).
    #[serde(default)]
    pub git: Option<Git>,
    /// Why there is no [`Work::git`].
    #[serde(default)]
    pub why: String,
    /// Closing it loses nothing: its turn is over, nothing waits, and its
    /// own worktree holds nothing or only pushed commits — what
    /// «Архивировать завершённые» closes.
    #[serde(default)]
    pub finished: bool,
}

/// A session's folder in git.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Git {
    /// The branch checked out; empty: a detached HEAD.
    #[serde(default)]
    pub branch: String,
    /// It works in a worktree of its own, made by the service.
    #[serde(default)]
    pub own_tree: bool,
    /// Changed and untracked files.
    #[serde(default)]
    pub changed: usize,
    /// The main branch it is compared with («origin/main»); empty: none found.
    #[serde(default)]
    pub main: String,
    /// Commits of HEAD that [`Git::main`] has not.
    #[serde(default)]
    pub ahead: usize,
    /// Commits made in its own worktree since it started; `None`: not one of ours.
    #[serde(default)]
    pub made: Option<usize>,
    /// Commits of HEAD that no remote-tracking branch has.
    #[serde(default)]
    pub unpushed: usize,
    /// The pull request of its branch, the latest when there are several.
    #[serde(default)]
    pub pull: Option<Pull>,
    /// Why pull requests are not known (GitHub off, no network); empty
    /// when they were asked and [`Git::pull`] is what came.
    #[serde(default)]
    pub pulls_unknown: String,
}

/// A pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pull {
    pub number: u32,
    #[serde(default)]
    pub title: String,
    /// The branch it merges.
    #[serde(default)]
    pub branch: String,
    pub state: PullState,
    #[serde(default)]
    pub draft: bool,
    /// Its labels: `train` — waiting for the merge train, `train-red` —
    /// its batch failed twice (`docs/TRAIN.md`).
    #[serde(default)]
    pub labels: Vec<String>,
    /// The commit its merge made on the base branch (a squash or rebase
    /// leaves the branch's own commits out of it); merged ones only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged_as: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    Merged,
    Closed,
    /// Open; also a state a newer build knows (#1132): it is still there.
    #[serde(other)]
    Open,
}

impl Git {
    /// The pull request of [`Git::branch`] among `pulls` (the latest first).
    pub fn find_pull(&mut self, pulls: &[Pull]) {
        if !self.branch.is_empty() {
            self.pull = pulls.iter().find(|p| p.branch == self.branch).cloned();
        }
    }
}

/// Gives the pull requests of the repository a folder is a checkout of.
pub trait PullSource: Send + Sync {
    /// The latest pull requests, the newest first, or why there are none
    /// (in words for the model).
    fn pulls(&self, dir: &Path) -> Result<Vec<Pull>, String>;
}

#[derive(Deserialize)]
struct Listed {
    number: u32,
    #[serde(default)]
    title: String,
    #[serde(default, rename = "headRefName")]
    branch: String,
    #[serde(default)]
    state: String,
    #[serde(default, rename = "isDraft")]
    draft: bool,
    #[serde(default)]
    labels: Vec<Label>,
    #[serde(default, rename = "mergeCommit")]
    merge_commit: Option<Oid>,
}

#[derive(Deserialize)]
struct Oid {
    #[serde(default)]
    oid: String,
}

#[derive(Deserialize)]
struct Label {
    #[serde(default)]
    name: String,
}

/// `gh pr list --json number,title,headRefName,state,isDraft,labels,mergeCommit`'s output.
pub fn parse(json: &[u8]) -> Result<Vec<Pull>, String> {
    let listed: Vec<Listed> = serde_json::from_slice(json).map_err(|e| format!("gh answered what is not a list of pull requests: {e}"))?;
    Ok(listed
        .into_iter()
        .map(|l| Pull {
            number: l.number,
            title: l.title.split_whitespace().collect::<Vec<_>>().join(" "),
            branch: l.branch,
            state: match l.state.as_str() {
                "MERGED" => PullState::Merged,
                "CLOSED" => PullState::Closed,
                _ => PullState::Open,
            },
            draft: l.draft,
            labels: l.labels.into_iter().map(|l| l.name).collect(),
            merged_as: l.merge_commit.map(|m| m.oid).filter(|o| !o.is_empty()),
        })
        .collect())
}

/// The pull requests as `gh` lists them, logged in as the user chose for agents.
pub struct Gh;

impl PullSource for Gh {
    fn pulls(&self, dir: &Path) -> Result<Vec<Pull>, String> {
        let token = github::for_gh()?;
        let max = PULLS_MAX.to_string();
        let args = ["pr", "list", "--state", "all", "--limit", &max, "--json", "number,title,headRefName,state,isDraft,labels,mergeCommit"];
        match output_within(&mut github::gh_in(dir, token.as_deref(), &args), WAIT) {
            Ok((true, out)) => parse(&out),
            Ok((false, _)) => Err("gh did not list the pull requests: the folder is not a GitHub repository or there is no sign-in".into()),
            Err(Waited::Spawn(e)) if e.kind() == io::ErrorKind::NotFound => Err(w::gh_missing().into()),
            Err(Waited::Spawn(e)) => Err(w::gh_failed(&e.to_string())),
            Err(Waited::TooLong) => Err(w::gh_silent(WAIT.as_secs())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_output_becomes_pull_requests_with_their_state_and_labels() {
        let json = br#"[{"number":994,"title":"Status\n of a project","headRefName":"claude/project-status","state":"OPEN","isDraft":false,
            "labels":[{"name":"train","color":"x"}]},{"number":979,"headRefName":"claude/project-groups","state":"MERGED","mergeCommit":{"oid":"abc123"}},
            {"number":12,"headRefName":"old","state":"CLOSED","isDraft":true}]"#;
        let pulls = parse(json).unwrap();
        assert_eq!(pulls.len(), 3);
        assert_eq!((pulls[0].number, pulls[0].title.as_str(), pulls[0].state), (994, "Status of a project", PullState::Open));
        assert_eq!(pulls[0].labels, ["train"]);
        assert_eq!((pulls[1].state, pulls[2].state, pulls[2].draft), (PullState::Merged, PullState::Closed, true));
        assert_eq!((pulls[0].merged_as.as_deref(), pulls[1].merged_as.as_deref()), (None, Some("abc123")), "a merge's own commit");
        assert!(parse(b"nope").is_err());
    }

    #[test]
    fn a_branch_finds_its_latest_pull_request_and_a_detached_head_none() {
        let pull = |number, branch: &str| Pull { number, title: String::new(), branch: branch.into(), state: PullState::Open, draft: false, labels: vec![], merged_as: None };
        let pulls = [pull(20, "nova/s1"), pull(10, "nova/s1"), pull(5, "main")];
        let mut git = Git { branch: "nova/s1".into(), ..Git::default() };
        git.find_pull(&pulls);
        assert_eq!(git.pull.map(|p| p.number), Some(20), "the newest first");
        let mut detached = Git::default();
        detached.find_pull(&[pull(1, "")]);
        assert_eq!(detached.pull, None);
    }

    #[test]
    fn an_older_service_s_work_reads_with_defaults() {
        let w: Work = serde_json::from_str(r#"{"id":3}"#).unwrap();
        assert_eq!(w, Work { id: 3, ..Work::default() });
        let g: Git = serde_json::from_str(r#"{"branch":"b","future":1}"#).unwrap();
        assert_eq!(g.branch, "b");
    }
}
