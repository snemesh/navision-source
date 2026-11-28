// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What «Проверить и закрыть» reads of a chat off the actor, on a thread of
//! its own: for every folder its tree worked in, the work from git and
//! GitHub ([`crate::hub::at_risk::read`]), the last commit of each branch
//! with work of its own, whether that is installed ([`super::install`]);
//! and the tree's journals for the live check and the files changed
//! ([`super::live`]). Blocks on git, GitHub and the disk; nothing is
//! fetched: «merged» is as the repository last heard of its remotes. No
//! timeout, as for every local git here; the pull requests have their
//! source's own.

use super::install::{self, Installs};
use super::judge::{Facts, Folder, Install, Tip};
use super::left;
use super::live::Scan;
use crate::hub::at_risk::{self, read::DETACHED, Found};
use crate::hub::worktree::git::{self, git};
use nova_agent::work::{PullSource, PullState};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// A session of the tree: its folder and its journal.
pub(in crate::hub) struct Member {
    pub id: u64,
    pub cwd: String,
    pub journal: PathBuf,
    /// A «Проверить и закрыть» subtask: its answer is a report ([`super::left::report`]).
    pub close: bool,
}

/// What the actor hands the thread.
pub(in crate::hub) struct Asked {
    /// The chat first, then every session under it.
    pub members: Vec<Member>,
    /// Its project's folders, where a deleted folder's branches are looked for.
    pub repos: Vec<String>,
    /// The folders of the sessions at work outside its tree.
    pub others: Vec<String>,
    /// The questions its tree's last answers left to the user.
    pub asks: Vec<String>,
    /// The close subtask whose «✅» asked for this look.
    pub after: Option<u64>,
    pub pulls: Arc<dyn PullSource>,
    pub installs: Arc<dyn Installs>,
}

/// Everything the rule needs ([`super::judge`]).
pub(in crate::hub) fn read(a: Asked) -> Facts {
    let mut all = Scan::default();
    let mut folders: Vec<Folder> = Vec::new();
    let (mut left, mut report) = (Vec::new(), None);
    for m in &a.members {
        let mut scan = Scan::default();
        scan.file(&m.journal);
        let edited: Vec<&String> = scan.edited.iter().filter(|p| inside(p, &m.cwd)).collect();
        let changed = scan.commits > 0 || !edited.is_empty();
        // What its commits touched is git's to tell (`docs_only`); its edits here.
        let docs_edits = edited.iter().all(|p| is_doc(p));
        all.runs.append(&mut scan.runs);
        if a.after == Some(m.id) {
            report = Some(left::report(&scan.answer));
            // «Ничего» in its report does not undo what its own words say is left (422, 423).
            left.extend(left::left_open(&left::body(&scan.answer)));
        } else if m.close {
            // A close subtask's earlier answer holds on a later press: a «❌»
            // or a report that leaves something is the person's to undo.
            left.extend(left::held(&scan.answer));
        } else {
            left.extend(left::left_open(&scan.answer));
        }
        if let Some(f) = folders.iter_mut().find(|f| f.cwd == m.cwd) {
            f.changed |= changed;
            f.docs &= docs_edits;
            continue;
        }
        let mut folder = look(&m.cwd, &a);
        folder.changed = changed;
        folder.docs &= docs_edits;
        folders.push(folder);
    }
    let since = folders.iter().flat_map(|f| &f.tips).map(|t| t.at).max();
    let live = match since {
        Some(since) => all.latest_since(since).cloned(),
        None => all.latest().cloned(),
    };
    Facts { folders, live, asks: a.asks, left, report }
}

/// Whether file `path` (as an edit tool named it) is in folder `cwd` or
/// its checkout: a relative path is the session's own.
fn inside(path: &str, cwd: &str) -> bool {
    let p = Path::new(path);
    if p.is_relative() {
        return true;
    }
    let top = git::repo(Path::new(cwd)).ok().flatten().map(|r| r.top).unwrap_or_else(|| PathBuf::from(cwd));
    p.starts_with(&top) || p.starts_with(cwd)
}

/// One folder's work, tips and installation.
fn look(cwd: &str, a: &Asked) -> Folder {
    let path = Path::new(cwd);
    let work = at_risk::read::read(path, &a.repos, &a.others, &mut |repo| a.pulls.pulls(repo));
    let dir = repo_dir(path, &a.repos);
    let tips = match (&work, &dir) {
        (Ok(found), Some(dir)) => tips(found, dir, path),
        _ => Vec::new(),
    };
    let install = match &dir {
        Some(dir) if !tips.is_empty() => installed(a.installs.as_ref(), dir, &tips),
        _ => Install::NotUsed,
    };
    let docs = match &work {
        Ok(found) => docs_only(found, dir.as_deref(), path),
        Err(_) => false,
    };
    Folder { cwd: cwd.to_string(), work, tips, install, changed: false, docs }
}

/// The repository's main folder: of the folder, else (gone) the first of
/// its project's that is one.
fn repo_dir(cwd: &Path, repos: &[String]) -> Option<PathBuf> {
    let of = |p: &Path| git::repo(p).ok().flatten().map(|r| r.main);
    if cwd.exists() {
        return of(cwd);
    }
    repos.iter().find_map(|r| of(Path::new(r)))
}

/// The last commit of each branch with the work of its own: commits outside
/// the default branch, made since its worktree began, or under a merged
/// pull request. A branch git cannot name (gone since) is skipped.
fn tips(found: &Found, repo: &Path, cwd: &Path) -> Vec<Tip> {
    fn merged(b: &at_risk::Branch) -> Option<&nova_agent::work::Pull> {
        b.pull.as_ref().filter(|p| p.state == PullState::Merged)
    }
    found
        .branches
        .iter()
        .filter(|b| b.left > 0 || b.made.unwrap_or(0) > 0 || merged(b).is_some())
        .filter_map(|b| {
            // A detached HEAD is the folder's own.
            let dir = if b.name == DETACHED && cwd.exists() { cwd } else { repo };
            let line = git(dir, ["log", "-1", "--format=%H %ct", &b.name]).ok()?;
            let (sha, secs) = line.trim().split_once(' ')?;
            Some(Tip { branch: b.name.clone(), sha: sha.into(), merged_as: merged(b).and_then(|p| p.merged_as.clone()), at: secs.parse::<i64>().ok()? * 1000 })
        })
        .collect()
}

/// Whether every tip is in what `installs` says is installed for `repo`.
fn installed(installs: &dyn Installs, repo: &Path, tips: &[Tip]) -> Install {
    let sha = match installs.installed(repo) {
        None => return Install::NotUsed,
        Some(Err(why)) => return Install::Unknown(why),
        Some(Ok(sha)) => sha,
    };
    for t in tips {
        let found = match install::contains(repo, &sha, &t.sha) {
            // A squashed or rebased pull request: the commit its merge made.
            Ok(false) => t.merged_as.as_deref().map_or(Ok(false), |m| install::contains(repo, &sha, m)),
            other => other,
        };
        match found {
            Ok(true) => {}
            Ok(false) => return Install::Lacks { branch: t.branch.clone(), sha },
            Err(why) => return Install::Unknown(why),
        }
    }
    Install::Has { sha }
}

/// Whether `path` is a document: under `docs/`, or Markdown or text.
fn is_doc(path: &str) -> bool {
    let p = path.to_lowercase();
    p.starts_with("docs/") || p.contains("/docs/") || [".md", ".markdown", ".txt", ".rst"].iter().any(|e| p.ends_with(e))
}

/// Whether every file the folder's own commits touched is a document: the
/// commits made on each of its branches since its worktree began. Unknown
/// (no start, git silent): not documents.
fn docs_only(found: &Found, repo: Option<&Path>, cwd: &Path) -> bool {
    let Some(repo) = repo else { return false };
    let mut any = false;
    for b in found.branches.iter().filter(|b| b.made.unwrap_or(0) > 0 || b.left > 0) {
        let Some(n) = b.made.filter(|n| *n > 0) else { return false };
        let dir = if b.name == DETACHED && cwd.exists() { cwd } else { repo };
        let Ok(files) = git(dir, ["log", "--format=", "--name-only", "-n", &n.to_string(), &b.name]) else { return false };
        for f in files.lines().filter(|l| !l.trim().is_empty()) {
            any = true;
            if !is_doc(f) {
                return false;
            }
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn documents_are_told_by_their_place_and_kind() {
        for p in ["docs/PHONE.md", "docs/phone/login.md", "README.md", "notes.txt", "/p/wt/docs/x.svg"] {
            assert!(is_doc(p), "{p}");
        }
        for p in ["crates/a/src/lib.rs", "scripts/promote", "Cargo.toml"] {
            assert!(!is_doc(p), "{p}");
        }
    }
}
