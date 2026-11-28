// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Which GitHub repository a task's folder is a checkout of: an event of
//! «snemesh/navision-source» runs the tasks whose folder is that repository's (any
//! worktree of it), not every task waiting for that kind of event. The
//! answer is behind [`RepoSource`]; [`Git`] asks git for the folder's
//! `origin`. It runs a program: callers keep it off threads that must
//! answer (`nova-agentd`'s `hub/trigger.rs`).

use crate::run::output_within;
use std::{
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

/// Gives the repository a folder is a checkout of.
pub trait RepoSource: Send + Sync {
    /// «owner/name» of `dir`'s GitHub repository, or `None` when it is none's.
    fn repo(&self, dir: &Path) -> Option<String>;
    /// The branch `dir` is on now; `None`: none (a detached head), or not known.
    fn branch(&self, _dir: &Path) -> Option<String> {
        None
    }
}

/// How long `git remote get-url` may take. It reads the folder's own git
/// config and touches no network: it answers at once. One that does not in
/// this time is stuck on the disk, and the task is taken for none's (the
/// log says so); git is killed.
const WAIT: Duration = Duration::from_secs(10);

/// The folder's `origin` as git says it.
pub struct Git;

impl RepoSource for Git {
    fn repo(&self, dir: &Path) -> Option<String> {
        let mut git = Command::new("git");
        git.args(["remote", "get-url", "origin"]).current_dir(dir).stdin(Stdio::null()).stderr(Stdio::null());
        match output_within(&mut git, WAIT) {
            Ok((true, out)) => of_url(String::from_utf8_lossy(&out).trim()),
            Ok((false, _)) => None,
            Err(_) => {
                tracing::warn!(dir = %dir.display(), "git did not say the folder's origin: no repository for it");
                None
            }
        }
    }

    fn branch(&self, dir: &Path) -> Option<String> {
        // As `remote get-url`: reads the folder's HEAD, at once (WAIT).
        let mut git = Command::new("git");
        git.args(["branch", "--show-current"]).current_dir(dir).stdin(Stdio::null()).stderr(Stdio::null());
        match output_within(&mut git, WAIT) {
            Ok((true, out)) => Some(String::from_utf8_lossy(&out).trim().to_string()).filter(|b| !b.is_empty()),
            _ => None,
        }
    }
}

/// «owner/name» of a GitHub remote's URL (https, ssh or scp-like), with or
/// without a user before the host (`https://me@github.com/…`, as a remote
/// with a login or a token in it is written).
pub fn of_url(url: &str) -> Option<String> {
    let rest = match ["https://", "http://", "ssh://"].iter().find_map(|p| url.strip_prefix(p)) {
        Some(rest) => without_user(rest).strip_prefix("github.com/")?,
        // scp-like: `git@github.com:owner/name`.
        None => without_user(url).strip_prefix("github.com:")?,
    };
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let (owner, name) = rest.split_once('/')?;
    (!owner.is_empty() && !name.is_empty() && !name.contains('/')).then(|| format!("{owner}/{name}"))
}

/// `rest` (what follows a URL's scheme) without the user it names before the host, if it names one.
fn without_user(rest: &str) -> &str {
    match rest.find('@') {
        // Before the path: an `@` after a `/` is the path's own.
        Some(at) if !rest[..at].contains('/') => &rest[at + 1..],
        _ => rest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_github_remote_names_its_repository() {
        assert_eq!(of_url("https://github.com/snemesh/navision-source.git").as_deref(), Some("snemesh/navision-source"));
        assert_eq!(of_url("git@github.com:snemesh/navision.git").as_deref(), Some("snemesh/navision"));
        assert_eq!(of_url("ssh://git@github.com/snemesh/navision-source").as_deref(), Some("snemesh/navision-source"));
        assert_eq!(of_url("https://user@github.com/snemesh/navision-source.git").as_deref(), Some("snemesh/navision-source"), "a user in it");
        assert_eq!(of_url("https://x-access-token:abc@github.com/snemesh/navision-source").as_deref(), Some("snemesh/navision-source"), "a token in it");
        assert_eq!(of_url("ssh://github.com/snemesh/navision-source").as_deref(), Some("snemesh/navision-source"));
        assert_eq!(of_url("https://evil.example/@github.com/a/b"), None, "another host, whatever its path says");
        assert_eq!(of_url("https://github.com.evil.example/a/b"), None);
        assert_eq!(of_url("git@gitlab.com:a/b.git"), None);
        assert_eq!(of_url("https://gitlab.com/a/b.git"), None);
        assert_eq!(of_url("https://github.com/demo"), None);
    }
}
