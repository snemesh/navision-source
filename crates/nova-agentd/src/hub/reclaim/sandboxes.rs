// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Stopped copies of NovaOS (`scripts/nova-sandbox`, `docs/SANDBOX.md`):
//! each keeps its homes and logs in `~/.local/state/nova-sandbox/NAME`
//! after `stop`. One goes when none of its user units (the compositor, its
//! bus, its Помощник) is active; one whose state cannot be told stays.
//!
//! No timeout on `systemctl --user is-active`: it asks the user's own
//! systemd, which answers at once, and asks no one.

use super::source::{Found, How, Look, Scope, Source};
use crate::words::reclaim as w;
use nova_agent::reclaim::Kind;
use std::process::{Command, Stdio};

pub struct Sandboxes;

/// A copy's units, as `scripts/nova-sandbox` names them.
const PARTS: [&str; 3] = ["", "-agents", "-bus"];

impl Source for Sandboxes {
    fn kind(&self) -> Kind {
        Kind::Sandbox
    }

    fn find(&self, scope: &Scope, look: &mut Look) {
        let Ok(dir) = std::fs::read_dir(&scope.sandboxes) else { return };
        let folders = dir.flatten().filter(|e| e.path().is_dir());
        let mut names: Vec<String> = folders.map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| named(n)).collect();
        names.sort();
        for name in names {
            let path = scope.sandboxes.join(&name);
            if let Some(why) = scope.holds(&path) {
                look.leave(path, None, why);
                continue;
            }
            match running(&name) {
                Ok(false) => look.offer(path, None, w::sandbox_stopped(&name), How::Folder),
                Ok(true) => look.leave(path, None, w::sandbox_running(&name)),
                Err(err) => look.leave(path, None, w::sandbox_unknown(&err)),
            }
        }
    }

    fn remove(&self, found: &Found, lease: &crate::hub::worktree::Lease) -> Result<(), String> {
        lease.covers(&found.path)?;
        let name = found.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // Started again since the look: it stays.
        if running(&name)? {
            return Err(w::sandbox_running(&name));
        }
        std::fs::remove_dir_all(&found.path).map_err(|e| crate::words::tree::not_removed(&e.to_string()))
    }
}

/// A name `scripts/nova-sandbox` gives (letters, digits and '-', at most 24).
fn named(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric()) && name.len() <= 24 && chars.all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Whether any unit of copy `name` is active.
fn running(name: &str) -> Result<bool, String> {
    for part in PARTS {
        let unit = format!("nova-sandbox-{name}{part}.service");
        let mut ask = Command::new("systemctl");
        ask.args(["--user", "is-active", "--quiet", &unit]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let status = ask.status();
        match status {
            Ok(s) if s.success() => return Ok(true),
            Ok(_) => {}
            Err(err) => return Err(err.to_string()),
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_names_a_sandbox_gets_are_looked_at() {
        assert!(named("brainset4") && named("fix-794"));
        assert!(!named("-x") && !named("a.b") && !named(&"a".repeat(25)) && !named(""));
    }

    #[test]
    fn a_held_copy_stays_and_one_never_started_goes() {
        let root = std::env::temp_dir().join(format!("nova-reclaim-sandboxes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for name in ["gone-copy-1", "held-copy-1", "not.a.copy"] {
            std::fs::create_dir_all(root.join(name).join("home")).unwrap();
        }
        let scope = Scope { sandboxes: root.clone(), busy: vec![root.join("held-copy-1/home")], ..Default::default() };
        let mut look = Look::default();
        Sandboxes.find(&scope, &mut look);
        // No unit of that name exists (or no systemd at all: then it is left, said why).
        if let [found] = look.found.as_slice() {
            assert_eq!(found.path, root.join("gone-copy-1"));
            Sandboxes.remove(found, &crate::hub::worktree::Lease::for_test(&found.path)).unwrap();
            assert!(!root.join("gone-copy-1").exists());
        }
        assert!(look.left.iter().any(|l| l.path == root.join("held-copy-1")));
        assert!(root.join("not.a.copy").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
