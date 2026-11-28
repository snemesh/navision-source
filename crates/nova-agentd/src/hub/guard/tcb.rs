// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Changes to a checkout's trusted base: the code that sees every key and
//! password, runs as root or decides what a caged agent may touch. Which
//! it is, the checkout says itself — NovaOS keeps the list as data,
//! `scripts/tcb-paths` (one path a line from the checkout's top, a folder
//! ends with `/`, `*` is a shell pattern, `#` a comment) — so any project
//! that keeps such a list gets the warning, and the list is never copied
//! here. A PR that touches it says so (`scripts/check-tcb`). Changing it
//! is ordinary work in such a project, so it is a quiet note, once a
//! session: on the card, not spoken by the dispatcher.

use super::rule::{Act, Hit, Rule, Scope};
use nova_agent::guard::Severity;
use std::path::Path;

/// Where a checkout keeps its list.
pub const LIST: &str = "scripts/tcb-paths";

/// A checkout's trusted base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tcb {
    /// The checkout's top folder.
    pub root: String,
    patterns: Vec<String>,
}

impl Tcb {
    /// The list of the checkout `cwd` is in: the nearest folder up from it
    /// with a `.git` of its own (a worktree's is a file), if it keeps one.
    /// Reads a few names and one small file: once per agent's start.
    pub fn find(cwd: &str) -> Option<Tcb> {
        let top = Path::new(cwd).ancestors().find(|dir| dir.join(".git").exists())?;
        let text = std::fs::read_to_string(top.join(LIST)).ok()?;
        Some(Tcb::parse(&top.to_string_lossy(), &text))
    }

    pub fn parse(root: &str, text: &str) -> Tcb {
        let patterns = text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).filter(|l| !l.is_empty()).map(String::from).collect();
        Tcb { root: root.trim_end_matches('/').to_string(), patterns }
    }

    /// The line of the list that covers `path` (absolute), if one does.
    pub fn covers(&self, path: &str) -> Option<&str> {
        let rel = path.strip_prefix(&self.root)?.strip_prefix('/')?;
        self.patterns.iter().map(String::as_str).find(|p| match p.strip_suffix('/') {
            Some(dir) => glob(dir, rel.split('/').take(dir.split('/').count()).collect::<Vec<_>>().join("/").as_str()) && rel.len() > dir.len(),
            None => glob(p, rel),
        })
    }
}

/// Whether `text` matches the shell pattern `pattern`: `*` is any run of
/// letters but `/`, `?` one letter.
fn glob(pattern: &str, text: &str) -> bool {
    let (p, t): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    // The classic two-pointer walk with one star to go back to (linear).
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < t.len() {
        if i < p.len() && (p[i] == '?' && t[j] != '/' || p[i] == t[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star.filter(|_| t[mark] != '/') {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

pub struct Trusted;

impl Rule for Trusted {
    fn check(&self, act: &Act, scope: &Scope, out: &mut Vec<Hit>) {
        let (Act::Edit { file }, Some(tcb)) = (act, scope.tcb) else { return };
        if let Some(line) = tcb.covers(&file.path) {
            out.push(Hit { rule: "tcb.edit", severity: Severity::Note, title: crate::words::guard::TCB_EDIT.get().into(), detail: crate::words::guard::TCB_EDIT_WHY.get(), path: Some(file.path.clone()), line: None, excerpt: format!("{LIST}: {line}"), once: true });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST_TEXT: &str = "# trusted\ncrates/nova-comp/\ncrates/nova-agentd/src/cage.rs\nscripts/install-*\nCargo.lock # third-party code\n";

    #[test]
    fn folders_files_and_patterns_of_the_list_cover_their_paths() {
        let t = Tcb::parse("/w/NovaOS/", LIST_TEXT);
        assert_eq!(t.covers("/w/NovaOS/crates/nova-comp/src/lock/mod.rs"), Some("crates/nova-comp/"));
        assert_eq!(t.covers("/w/NovaOS/crates/nova-agentd/src/cage.rs"), Some("crates/nova-agentd/src/cage.rs"));
        assert_eq!(t.covers("/w/NovaOS/scripts/install-wifi"), Some("scripts/install-*"));
        assert_eq!(t.covers("/w/NovaOS/Cargo.lock"), Some("Cargo.lock"));
        for not in ["/w/NovaOS/crates/nova-comp-x/a.rs", "/w/NovaOS/crates/nova-agentd/src/hub/mod.rs", "/w/NovaOS/scripts/install/x", "/elsewhere/crates/nova-comp/a.rs", "/w/NovaOS/crates/nova-comp"] {
            assert_eq!(t.covers(not), None, "{not}");
        }
    }

    #[test]
    fn the_checkout_says_its_list_itself() {
        let dir = std::env::temp_dir().join(format!("nova-guard-tcb-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::create_dir_all(dir.join("crates/x")).unwrap();
        std::fs::write(dir.join(".git"), "gitdir: /elsewhere\n").unwrap();
        std::fs::write(dir.join(LIST), LIST_TEXT).unwrap();
        let t = Tcb::find(&dir.join("crates/x").to_string_lossy()).expect("found from inside");
        assert_eq!(t.root, dir.to_string_lossy());
        std::fs::remove_file(dir.join(LIST)).unwrap();
        assert_eq!(Tcb::find(&dir.to_string_lossy()), None, "a checkout without a list has none");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
