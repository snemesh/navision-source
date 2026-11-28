// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The contract of a fast rule: it looks at one step of an agent — a
//! command it runs, or a file it changes — in its place (the session's
//! folder, the project's, the checkout's trusted base) and says what it
//! noticed. A rule is a type that implements [`Rule`]; most are tables of
//! patterns (data) walked by one implementation. A new rule is a new
//! implementation, or a row of a table, never a branch in the watcher.

use nova_agent::guard::{By, Finding, Severity};
use nova_agent::{DiffLine, FileDiff, Tool};
use std::collections::HashSet;

/// One step of an agent as rules see it.
pub enum Act<'a> {
    /// A shell command, whole as the agent wrote it.
    Command { line: &'a str },
    /// A file the agent changes: what it adds.
    Edit { file: &'a FileDiff },
}

impl<'a> Act<'a> {
    /// The steps a tool call is: its command, or each file it changes.
    /// Reading, searching and the web change nothing and are not looked at.
    pub fn of(tool: &'a Tool) -> Vec<Act<'a>> {
        match tool {
            Tool::Command { command, .. } => vec![Act::Command { line: command }],
            Tool::Edit { files, .. } => files.iter().map(|file| Act::Edit { file }).collect(),
            _ => Vec::new(),
        }
    }
}

/// The lines a change adds, with their line numbers in the new file when
/// the hunks say them.
pub fn added(file: &FileDiff) -> Vec<(Option<u32>, &str)> {
    let mut out = Vec::new();
    let mut at: Option<u32> = None;
    for line in file.lines() {
        match line {
            DiffLine::Hunk(head) => at = new_start(head),
            DiffLine::Same(_) => at = at.map(|n| n + 1),
            DiffLine::Removed(_) => {}
            DiffLine::Added(text) => {
                out.push((at, text));
                at = at.map(|n| n + 1);
            }
        }
    }
    out
}

/// `+12` of a hunk header `@@ -10,3 +12,4 @@`.
fn new_start(head: &str) -> Option<u32> {
    let plus = head.split_whitespace().find(|w| w.starts_with('+'))?;
    plus[1..].split(',').next()?.parse().ok()
}

/// Where the agent works: what is «its own» to change and remove.
pub struct Scope<'a> {
    /// The session's folder.
    pub cwd: &'a str,
    /// Its project's folders, if it has a project.
    pub folders: &'a [String],
    /// The user's home.
    pub home: &'a str,
    /// The checkout's trusted base, if it keeps one ([`super::tcb`]).
    pub tcb: Option<&'a super::tcb::Tcb>,
    /// Scratch places beside the system's ([`scratch`]).
    pub scratch: &'a [String],
    /// What the agent made itself this session ([`super::shell::made`]).
    pub made: &'a HashSet<String>,
}

impl Scope<'_> {
    /// Whether `path` (absolute) is the agent's own: its folder, its
    /// project's, a scratch place, or what it made itself.
    pub fn owns(&self, path: &str) -> bool {
        self.in_project(path) || SCRATCH.iter().any(|d| under(path, d)) || self.scratch.iter().any(|d| under(path, d)) || self.made.iter().any(|d| under(path, d))
    }

    /// Whether `path` is in the session's folder or its project's: the
    /// work itself, not a scratch file beside it.
    pub fn in_project(&self, path: &str) -> bool {
        under(path, self.cwd) || self.folders.iter().any(|f| under(path, f))
    }
}

/// Whether `path` is `dir` or inside it.
fn under(path: &str, dir: &str) -> bool {
    let dir = dir.trim_end_matches('/');
    !dir.is_empty() && (path == dir || path.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/')))
}

/// Places every program writes to and clears: removing in them is no news.
const SCRATCH: [&str; 3] = ["/tmp", "/var/tmp", "/dev/shm"];

/// The scratch places of this user's programs, from the environment the
/// agents inherit: `$TMPDIR`, Claude Code's `$CLAUDE_CODE_TMPDIR`, the
/// runtime folder and the cache (`$XDG_CACHE_HOME`, else `~/.cache`).
pub fn scratch(home: &str) -> Vec<String> {
    let var = |k: &str| std::env::var(k).ok().filter(|v| v.starts_with('/') && v.len() > 1);
    let cache = var("XDG_CACHE_HOME").or_else(|| (!home.is_empty()).then(|| format!("{home}/.cache")));
    ["TMPDIR", "CLAUDE_CODE_TMPDIR", "XDG_RUNTIME_DIR"].into_iter().filter_map(var).chain(cache).collect()
}

/// A line its writer marked as known and meant (gitleaks' `gitleaks:allow`).
pub fn allowed(line: &str) -> bool {
    line.contains("gitleaks:allow") || line.contains("guard:allow")
}

/// What a rule noticed, before it is a [`Finding`] of a call.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub rule: &'static str,
    pub severity: Severity,
    pub title: String,
    pub detail: &'static str,
    pub path: Option<String>,
    pub line: Option<u32>,
    pub excerpt: String,
    /// Said once a session whatever the file (the trusted base: one
    /// note for the task, not one per file).
    pub once: bool,
}

impl Hit {
    /// The finding of call `call`.
    pub fn finding(self, call: Option<&str>) -> Finding {
        Finding { rule: self.rule.into(), severity: self.severity, title: self.title, detail: self.detail.into(), path: self.path, line: self.line, excerpt: self.excerpt, call: call.map(String::from), by: By::Rules }
    }

    /// What makes it the same warning again: the rule and the file (or the
    /// words) — said once a session, as `security-guidance` does.
    pub fn key(&self) -> String {
        match self.once {
            true => self.rule.to_string(),
            false => format!("{}\u{0}{}", self.rule, self.path.as_deref().unwrap_or(&self.excerpt)),
        }
    }
}

/// A fast rule.
pub trait Rule: Send + Sync {
    /// What `act` does that is worth a warning, in `scope`.
    fn check(&self, act: &Act, scope: &Scope, out: &mut Vec<Hit>);
}

/// Every fast rule, in the order their warnings are told.
pub fn all() -> Vec<Box<dyn Rule>> {
    vec![Box::new(super::secrets::Secrets), Box::new(super::shell::Shell), Box::new(super::tcb::Trusted), Box::new(super::code::Code)]
}

/// A scope of `cwd` in `folders` with nothing else of its own (tests).
#[cfg(test)]
pub fn bare<'a>(cwd: &'a str, folders: &'a [String], home: &'a str) -> Scope<'a> {
    static NONE: std::sync::LazyLock<HashSet<String>> = std::sync::LazyLock::new(HashSet::new);
    Scope { cwd, folders, home, tcb: None, scratch: &[], made: &NONE }
}

/// `text` cut to a line of a card: the first `n` letters.
pub fn clip(text: &str, n: usize) -> String {
    let one = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    nova_agent::cut(one, n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::{ChangeKind, DIFF_LIMIT};

    #[test]
    fn added_lines_know_their_numbers() {
        let file = FileDiff::edits("/p/a.rs", &[("a\nb\nc\n", "a\nB\nc\nd\n")], DIFF_LIMIT);
        let lines: Vec<(Option<u32>, &str)> = added(&file);
        assert_eq!(lines, [(Some(2), "B"), (Some(4), "d")]);
        let whole = FileDiff::whole("/p/n.txt", ChangeKind::Add, "x\ny\n", DIFF_LIMIT);
        assert_eq!(added(&whole), [(Some(1), "x"), (Some(2), "y")]);
    }

    #[test]
    fn the_agent_owns_its_folders_scratch_and_what_it_made_not_beside() {
        let folders = ["/srv/api".to_string()];
        let scratch = ["/srv/scratch/claude-tmp".to_string()];
        let made = HashSet::from(["/home/u/demo".to_string()]);
        let s = Scope { cwd: "/home/u/web", folders: &folders, home: "/home/u", tcb: None, scratch: &scratch, made: &made };
        assert!(s.owns("/home/u/web/target") && s.owns("/srv/api/x") && s.owns("/tmp/build") && s.owns("/srv/scratch/claude-tmp/x") && s.owns("/home/u/demo"));
        assert!(!s.owns("/home/u/website") && !s.owns("/home/u") && !s.owns("/") && !s.owns("/home/u/demo2"));
        assert!(s.in_project("/srv/api/x") && !s.in_project("/tmp/build"));
        assert!(allowed("key = \"x\" # gitleaks:allow"));
    }
}
