// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a source of leftovers is ([`Source`]: find, size, remove) and the
//! one set of rules every source asks before it offers anything ([`Scope`]):
//! what the user and the session are using is never offered.

use crate::hub::worktree::Lease;
use nova_agent::reclaim::Kind;
use std::path::{Path, PathBuf};

/// Something a source offers to remove.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub why: String,
    /// What the source needs to remove it as it was looked at.
    pub how: How,
}

/// How a found thing goes: the source's own detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum How {
    /// Its folder, whole.
    Folder,
    /// A worktree, by git, its branch as [`super::git::Branch`] says.
    Worktree(super::git::Branch),
    /// A branch, only while it is still at this commit.
    Branch(String),
}

/// Something looked at and left, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub why: String,
}

/// What a look found: offers and what was left.
#[derive(Debug, Default)]
pub struct Look {
    pub found: Vec<Found>,
    pub left: Vec<Left>,
}

impl Look {
    pub fn offer(&mut self, path: PathBuf, branch: Option<String>, why: String, how: How) {
        self.found.push(Found { path, branch, why, how });
    }

    pub fn leave(&mut self, path: PathBuf, branch: Option<String>, why: String) {
        self.left.push(Left { path, branch, why });
    }
}

/// A source of leftovers (a worktree, a branch, a build, a copy of NovaOS).
/// Everything here blocks on git and the disk: it runs on the sweep's
/// thread, never on the actor. A new kind of leftover is a new source and
/// a line in [`super::sources`].
pub trait Source: Send + Sync {
    fn kind(&self) -> Kind;
    /// What can go and what stays, by the rules of `scope`.
    fn find(&self, scope: &Scope, look: &mut Look);
    /// What `found` takes on the disk.
    fn size(&self, found: &Found) -> u64 {
        nova_paths::size::dir_size(&found.path, usize::MAX, &|| true).unwrap_or(0)
    }
    /// The checkout whose lease guards `found` ([`crate::hub::worktree::lease`]):
    /// nothing is removed where an open session works.
    fn guards(&self, found: &Found) -> PathBuf {
        found.path.clone()
    }
    /// Remove `found`, under `lease` on [`Source::guards`].
    fn remove(&self, found: &Found, lease: &Lease) -> Result<(), String>;
}

/// Where the sources look and what they must leave.
#[derive(Debug, Default, Clone)]
pub struct Scope {
    /// The repositories' main folders.
    pub repos: Vec<PathBuf>,
    /// Folders open sessions work in, worktrees being made, removed or
    /// tidied: nothing at or around them is offered.
    pub busy: Vec<PathBuf>,
    /// Never touched, nor anything in them: where NovaOS is promoted from
    /// and installed, this service's own program.
    pub sealed: Vec<PathBuf>,
    /// Programs running: the folder each works in or runs from, its name
    /// and pid.
    pub programs: Vec<(PathBuf, String, u32)>,
    /// Where the copies of NovaOS keep their homes (`scripts/nova-sandbox`).
    pub sandboxes: PathBuf,
}

impl Scope {
    /// Why `path` must stay, whatever its source thinks of it; `None`: the
    /// source decides.
    pub fn holds(&self, path: &Path) -> Option<String> {
        use crate::words::reclaim as w;
        if self.sealed.iter().any(|s| s.starts_with(path) || path.starts_with(s)) {
            return Some(w::sealed().into());
        }
        if self.repos.iter().any(|r| r.starts_with(path)) {
            return Some(w::main_folder().into());
        }
        if self.busy.iter().any(|b| b.starts_with(path)) {
            return Some(w::open_chat().into());
        }
        self.programs.iter().find(|(at, ..)| at.starts_with(path)).map(|(_, name, pid)| w::program(name, *pid))
    }
}

/// The programs running now, from `/proc`: the folder each works in and
/// the one it runs from (a build in a worktree's `target`). Another
/// user's are not readable and not ours to mind.
pub fn programs() -> Vec<(PathBuf, String, u32)> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    let me = std::process::id();
    let mut out = Vec::new();
    for e in dir.flatten() {
        let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()).filter(|&p| p != me) else { continue };
        let base = e.path();
        let name = std::fs::read_to_string(base.join("comm")).map(|s| s.trim().to_string()).unwrap_or_default();
        for link in ["cwd", "exe"] {
            if let Ok(to) = std::fs::read_link(base.join(link)) {
                // A program whose file was removed still runs from it.
                let to = to.to_string_lossy();
                out.push((PathBuf::from(to.strip_suffix(" (deleted)").unwrap_or(&to)), name.clone(), pid));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_user_and_the_session_use_stays() {
        let scope = Scope {
            repos: vec!["/r".into()],
            busy: vec!["/r/.nova/worktrees/s2/src".into(), "/r".into()],
            sealed: vec!["/home/u/.local/state/nova/promote".into()],
            programs: vec![("/r/.nova/worktrees/s3/target/release/nova-comp".into(), "nova-comp".into(), 42)],
            sandboxes: "/home/u/.local/state/nova-sandbox".into(),
        };
        let held = |p: &str| nova_words::lang::with(nova_words::lang::Lang::Ru, || scope.holds(Path::new(p)));
        assert_eq!(held("/r/.nova/worktrees/s1"), None, "a session in the main folder holds no worktree");
        assert_eq!(held("/r").as_deref(), Some("основная папка проекта"));
        assert!(held("/r/.nova/worktrees/s2").unwrap().contains("чат"));
        assert!(held("/r/.nova/worktrees/s3/target").unwrap().contains("nova-comp (pid 42)"));
        assert!(held("/home/u/.local/state/nova/promote/target").is_some(), "nothing inside the promote worktree");
        assert!(held("/home/u/.local/state").is_some(), "nor around it");
        assert!(programs().iter().all(|(_, _, pid)| *pid != std::process::id()), "not ourselves");
    }
}
