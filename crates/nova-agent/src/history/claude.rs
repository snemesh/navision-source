// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Claude Code's sessions: `~/.claude/projects/<folder, dashed>/<id>.jsonl`,
//! a line per entry. Read tolerantly, the least that names a session:
//!
//! - from the start: `cwd`, `gitBranch`, `entrypoint` (`cli`,
//!   `claude-desktop`, `claude-vscode`, `sdk-*`) and `timestamp` of the
//!   first entry that has them, and the first prompt of the user — a
//!   `user` entry that is no subagent's (`isSidechain`), no note of the CLI
//!   (`isMeta`) and no command echo (`<command-name>…`);
//! - from the end: the name the user gave (`custom-title`/`customTitle`),
//!   else one a model gave (`ai-title`, older `summary`), else the last
//!   prompt (`last-prompt`), and the latest branch.
//!
//! Subagents' files lie deeper (`<id>/subagents/…`) and are not listed; a
//! subagent's entries kept in the session's own file (`isSidechain`) are
//! passed over, as the chat's read back passes them ([`super::past`]), and a
//! file of nothing but such entries is no session.
//! A file without a folder to continue in, or without any prompt or name,
//! is no session to show.

use super::{cli_note, first_line, read, time, HistorySource, Listing, Origin, Past, Watched};
use crate::Provider;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct ClaudeHistory {
    root: PathBuf,
}

impl ClaudeHistory {
    /// The sessions under `root` (`~/.claude/projects`).
    pub fn new(root: impl Into<PathBuf>) -> ClaudeHistory {
        ClaudeHistory { root: root.into() }
    }
}

impl HistorySource for ClaudeHistory {
    fn provider(&self) -> Provider {
        Provider::CLAUDE
    }

    fn list(&mut self) -> Listing {
        let mut listing = Listing { files: Vec::new(), watch: vec![Watched::Dir(self.root.clone())] };
        let Ok(dirs) = std::fs::read_dir(&self.root) else { return listing };
        for dir in dirs.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())) {
            let dir = dir.path();
            if let Ok(files) = std::fs::read_dir(&dir) {
                listing.files.extend(files.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")));
            }
            listing.watch.push(Watched::Dir(dir));
        }
        listing
    }

    fn transcript(&self, path: &Path) -> Vec<(i64, crate::wire::Item)> {
        std::fs::File::open(path).map(|f| super::past::claude::transcript(f).finish()).unwrap_or_default()
    }

    fn read(&self, path: &Path) -> Option<Past> {
        let id = path.file_stem()?.to_str()?.to_string();
        let mut past = Past { provider: Provider::CLAUDE, id, cwd: String::new(), title: String::new(), started: 0, updated: 0, branch: None, origin: Origin::Other, named: false, filed: None, gone: false };
        let mut prompt = String::new();
        let (mut own, mut sidechain) = (false, false);
        for line in read::head(path) {
            if line.get("isSidechain").and_then(Value::as_bool) == Some(true) {
                sidechain = true;
                continue;
            }
            own = true;
            take(&mut past, &line);
            if prompt.is_empty() && line.get("type").and_then(Value::as_str) == Some("user") {
                prompt = said(&line).map(first_line).unwrap_or_default();
            }
        }
        if sidechain && !own {
            // A whole subagent's file kept beside the sessions.
            return None;
        }
        // The latest of each kind wins: the tail reads from old to new.
        let (mut name, mut ai_name, mut last_prompt) = (String::new(), String::new(), String::new());
        for line in read::tail(path) {
            if line.get("isSidechain").and_then(Value::as_bool) == Some(true) {
                continue;
            }
            match line.get("type").and_then(Value::as_str) {
                Some("custom-title") => name = read::text(&line, "customTitle").map(first_line).unwrap_or(name),
                Some("ai-title") => ai_name = read::text(&line, "aiTitle").map(first_line).unwrap_or(ai_name),
                Some("summary") => ai_name = read::text(&line, "summary").map(first_line).unwrap_or(ai_name),
                Some("last-prompt") => last_prompt = read::text(&line, "lastPrompt").map(first_line).unwrap_or(last_prompt),
                _ => {}
            }
            if let Some(branch) = read::text(&line, "gitBranch").filter(|b| *b != "HEAD") {
                past.branch = Some(branch.into());
            }
            if past.cwd.is_empty() {
                // The head held no whole line (a first message past its
                // window): a later entry tells the folder and where it ran,
                // but its time is no start.
                let started = past.started;
                take(&mut past, &line);
                past.started = started;
            }
        }
        if past.started == 0 {
            past.started = std::fs::metadata(path).and_then(|m| m.created()).map_or(0, time::ms);
        }
        past.named = !name.is_empty();
        past.title = [name, ai_name, prompt, last_prompt].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
        (!past.cwd.is_empty() && !past.title.is_empty()).then_some(past)
    }
}

/// What an entry tells of the session, where it is still unknown.
fn take(past: &mut Past, line: &Value) {
    if past.cwd.is_empty() {
        if let Some(cwd) = read::text(line, "cwd") {
            past.cwd = cwd.into();
        }
    }
    if past.branch.is_none() {
        past.branch = read::text(line, "gitBranch").filter(|b| *b != "HEAD").map(String::from);
    }
    if past.origin == Origin::Other {
        if let Some(entry) = read::text(line, "entrypoint") {
            past.origin = origin(entry);
        }
    }
    if past.started == 0 {
        past.started = read::text(line, "timestamp").and_then(time::parse).unwrap_or(0);
    }
}

/// Where `entrypoint` says the session was started.
fn origin(entrypoint: &str) -> Origin {
    match entrypoint {
        "cli" => Origin::Terminal,
        "claude-desktop" => Origin::Desktop,
        e if e.contains("vscode") || e.contains("jetbrains") || e.contains("ide") => Origin::Editor,
        e if e.starts_with("sdk") => Origin::Sdk,
        _ => Origin::Other,
    }
}

/// The user's own words in a `user` entry: none for the CLI's notes, a
/// tool's result or a command's echo.
fn said(line: &Value) -> Option<&str> {
    if line.get("isMeta").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let content = line.get("message")?.get("content")?;
    let text = match content {
        Value::String(s) => s.as_str(),
        Value::Array(parts) => parts.iter().find(|p| p.get("type").and_then(Value::as_str) == Some("text")).and_then(|p| p.get("text")).and_then(Value::as_str)?,
        _ => return None,
    };
    let t = text.trim_start();
    let echo = cli_note(t) || t.starts_with("Caveat:") || t.starts_with("[Request interrupted");
    (!t.is_empty() && !echo).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session(dir: &Path, name: &str, lines: &[&str]) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        path
    }

    #[test]
    fn a_terminal_session_reads_its_folder_branch_and_name() {
        let root = std::env::temp_dir().join(format!("nova-claude-history-{}", std::process::id()));
        let dir = root.join("-home-u-web");
        std::fs::create_dir_all(dir.join("abc").join("subagents")).unwrap();
        let path = session(&dir, "abc.jsonl", &[
            r#"{"type":"queue-operation","operation":"enqueue","timestamp":"2026-10-25T18:01:07.620Z","content":"x"}"#,
            r#"{"type":"user","isMeta":true,"message":{"role":"user","content":"<local-command-caveat>Caveat: …"},"cwd":"/home/u/web","gitBranch":"main","entrypoint":"cli","timestamp":"2026-10-25T18:01:07.700Z"}"#,
            r#"{"type":"user","message":{"role":"user","content":[{"type":"text","text":"\nПочини вход\nпожалуйста"}]},"cwd":"/home/u/web","entrypoint":"cli","timestamp":"2026-10-25T18:01:08Z"}"#,
            "{broken",
            r#"{"type":"assistant","message":{"content":[]},"gitBranch":"fix-login"}"#,
        ]);
        session(&dir.join("abc").join("subagents"), "agent-1.jsonl", &[r#"{"type":"user","isSidechain":true}"#]);
        let mut h = ClaudeHistory::new(&root);
        let listing = h.list();
        assert_eq!(listing.files, std::slice::from_ref(&path), "subagents lie deeper and are not sessions");
        assert_eq!(listing.watch, [Watched::Dir(root.clone()), Watched::Dir(dir.clone())]);
        let past = h.read(&path).unwrap();
        assert_eq!((past.id.as_str(), past.cwd.as_str(), past.title.as_str()), ("abc", "/home/u/web", "Почини вход"), "the CLI's caveat is no prompt");
        assert_eq!((past.branch.as_deref(), past.origin, past.started), (Some("fix-login"), Origin::Terminal, time::parse("2026-10-25T18:01:07.620Z").unwrap()), "the latest branch; the first entry's time");
        // The user's name wins; a later rename wins over an earlier one.
        std::fs::write(&path, std::fs::read_to_string(&path).unwrap() + "{\"type\":\"custom-title\",\"customTitle\":\"Вход\"}\n{\"type\":\"custom-title\",\"customTitle\":\"Вход через Google\"}\n").unwrap();
        assert_eq!(h.read(&path).unwrap().title, "Вход через Google");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_subagent_inside_the_session_hides_neither_it_nor_its_latest_name() {
        let dir = std::env::temp_dir().join(format!("nova-claude-sidechain-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let h = ClaudeHistory::new(&dir);
        // #493: a subagent worked early on, its entries in the session's own file.
        let path = session(&dir, "s.jsonl", &[
            r#"{"type":"user","message":{"content":"Найди баг"},"cwd":"/p","timestamp":"2026-10-25T18:00:00Z"}"#,
            r#"{"type":"user","isSidechain":true,"message":{"content":"Задача субагента"},"cwd":"/p","timestamp":"2026-10-25T18:00:01Z"}"#,
            r#"{"type":"ai-title","aiTitle":"Поиск бага"}"#,
            r#"{"type":"ai-title","aiTitle":"Баг в разборе времени"}"#,
        ]);
        let past = h.read(&path).unwrap();
        assert_eq!(past.title, "Баг в разборе времени", "#493: the latest title a model gave");
        assert_eq!(past.started, time::parse("2026-10-25T18:00:00Z").unwrap());
        // A message that starts like HTML is the user's own.
        let html = session(&dir, "h.jsonl", &[r#"{"type":"user","message":{"content":"<div> не по центру"},"cwd":"/p"}"#]);
        assert_eq!(h.read(&html).unwrap().title, "<div> не по центру");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_first_message_past_the_head_takes_no_late_time_for_its_start() {
        let dir = std::env::temp_dir().join(format!("nova-claude-bigstart-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let paste = "x".repeat(2 * read::END as usize);
        let first = format!(r#"{{"type":"user","message":{{"content":"{paste}"}},"cwd":"/p","timestamp":"2020-01-01T00:00:00Z"}}"#);
        let path = session(&dir, "b.jsonl", &[&first, r#"{"type":"assistant","message":{"content":[]},"cwd":"/p","entrypoint":"cli","timestamp":"2026-10-25T18:00:00Z"}"#, r#"{"type":"last-prompt","lastPrompt":"Дальше"}"#]);
        let past = ClaudeHistory::new(&dir).read(&path).unwrap();
        assert_eq!((past.cwd.as_str(), past.origin, past.title.as_str()), ("/p", Origin::Terminal, "Дальше"));
        assert_ne!(past.started, time::parse("2026-10-25T18:00:00Z").unwrap(), "#493: a late entry's time is no start");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_is_no_session_is_skipped_not_an_error() {
        let dir = std::env::temp_dir().join(format!("nova-claude-skip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let h = ClaudeHistory::new(&dir);
        let no_prompt = session(&dir, "a.jsonl", &[r#"{"type":"user","message":{"content":"<command-name>/clear</command-name>"},"cwd":"/p"}"#]);
        let no_folder = session(&dir, "b.jsonl", &[r#"{"type":"user","message":{"content":"hi"}}"#]);
        let garbage = session(&dir, "c.jsonl", &["\u{0}\u{1}binary", "[1,2,3]", "null"]);
        let sidechain = session(&dir, "d.jsonl", &[r#"{"type":"user","isSidechain":true,"message":{"content":"task"},"cwd":"/p"}"#]);
        for p in [no_prompt, no_folder, garbage, sidechain, dir.join("missing.jsonl")] {
            assert_eq!(h.read(&p), None, "{}", p.display());
        }
        // Only a name, from Claude Desktop: still a session.
        let named = session(&dir, "e.jsonl", &[r#"{"type":"system","cwd":"/p","entrypoint":"claude-desktop"}"#, r#"{"type":"ai-title","aiTitle":"Обзор кода"}"#]);
        let past = h.read(&named).unwrap();
        assert_eq!((past.title.as_str(), past.origin), ("Обзор кода", Origin::Desktop));
        assert!(!past.named, "a model's title is no name the user or the app gave");
        assert!(ClaudeHistory::new(dir.join("none")).list().files.is_empty(), "the CLI never ran: nothing, no error");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn origins_by_entrypoint() {
        assert_eq!(origin("cli"), Origin::Terminal);
        assert_eq!(origin("claude-desktop"), Origin::Desktop);
        assert_eq!(origin("claude-vscode"), Origin::Editor);
        assert_eq!(origin("sdk-cli"), Origin::Sdk);
        assert_eq!(origin("mobile"), Origin::Other);
    }
}
