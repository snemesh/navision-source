// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whether a chat's work was checked live, as its journal tells it: a test
//! session of NovaOS's tools (`test_start` … `test_finish`, the way
//! `/check-live` and every test of a person's path end) that finished, and
//! what it noted as a bug. Only what an agent did through the tools counts,
//! never its words: «проверил вживую» in an answer proves nothing, and a
//! merge proves nothing about a live check either.
//!
//! The journals are read line by line on the close check's thread; only
//! lines of tool calls, messages and words are parsed, so a long chat costs
//! a scan. The latest answer is kept for [`super::left`].

use nova_agent::{
    wire::{Entry, Item},
    Event, Tool,
};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    path::Path,
};

/// How a tool call's start and end read in a journal line: only such
/// lines are parsed.
const TOOL_EVENT: &str = r#""type":"tool_"#;
/// How a message to the agent and its words read: the latest answer is kept.
const USER: &str = r#""type":"user""#;
const TEXT: &str = r#""type":"text""#;

/// git's commands that make commits.
const COMMITTING: [&str; 7] = ["commit", "merge", "cherry-pick", "rebase", "am", "revert", "pull"];

/// git's options that take the next word as their value.
const WITH_VALUE: [&str; 6] = ["-C", "-c", "--git-dir", "--work-tree", "--namespace", "--exec-path"];

/// Whether shell `command` may make a commit: in any of its simple commands
/// ([`simple`]), git however called (`/usr/bin/git`), its options skipped
/// (`-C dir -c k=v`), and its subcommand one of [`COMMITTING`]. A false
/// «yes» only asks for a live check.
fn commits(command: &str) -> bool {
    simple(command).iter().any(|words| {
        let Some(at) = words.iter().position(|w| w == "git" || w.ends_with("/git")) else { return false };
        let mut rest = words[at + 1..].iter();
        while let Some(w) = rest.next() {
            if WITH_VALUE.contains(&w.as_str()) {
                rest.next();
            } else if !w.starts_with('-') {
                return COMMITTING.contains(&w.as_str());
            }
        }
        false
    })
}

/// Shell `command`'s simple commands, each as its words: split at `;`, `&`,
/// `|`, newlines and parentheses outside quotes; words split at blanks
/// outside quotes, the quotes dropped (`-c user.name='A B'` is two words).
fn simple(command: &str) -> Vec<Vec<String>> {
    let (mut all, mut words, mut word) = (Vec::new(), Vec::new(), String::new());
    let mut quote: Option<char> = None;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            // A backslash and a newline join lines, in double quotes too.
            (Some('"') | None, '\\') => word.extend(chars.next().filter(|n| *n != '\n')),
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => quote = Some(c),
            (None, c) if c.is_whitespace() && c != '\n' => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            (None, ';' | '&' | '|' | '\n' | '(' | ')') => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
                if !words.is_empty() {
                    all.push(std::mem::take(&mut words));
                }
            }
            (None, c) => word.push(c),
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    if !words.is_empty() {
        all.push(words);
    }
    all
}

/// One test session that finished.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Run {
    /// When it started (Unix ms): what it saw was built before this.
    pub started: i64,
    /// When it finished (Unix ms).
    pub at: i64,
    /// Its verdict, as the agent wrote it.
    pub verdict: String,
    /// Its notes of kind «bug».
    pub bugs: usize,
}

/// The test sessions found, in the order they finished.
#[derive(Debug, Default)]
pub(super) struct Scan {
    pub runs: Vec<Run>,
    /// The files the agents' edit tools changed.
    pub edited: std::collections::BTreeSet<String>,
    /// Shell commands that made a commit (`git commit`, `git merge`…).
    pub commits: usize,
    /// The agent's words since the person's last message, its answers to
    /// the service's own messages in ([`super::left`] reads it).
    pub answer: String,
    /// A test started at (ms), and its bugs so far.
    open: Option<(i64, usize)>,
    /// Calls not finished yet: what each was.
    calls: HashMap<String, Call>,
}

#[derive(Debug)]
enum Call {
    Start,
    Bug,
    Finish(String),
}

impl Scan {
    /// One entry of a journal, in its order.
    pub fn entry(&mut self, e: &Entry) {
        match &e.item {
            // What the person says starts its answer anew; the service's own
            // messages to it («[обновления задач]») do not: a reply to them
            // («[молчу]») does not take back what was left to the person.
            Item::User { source: None, .. } => self.answer.clear(),
            Item::User { .. } => self.answer.push('\n'),
            // Its own words only, not a subagent's.
            Item::Agent { event: Event::Text { delta, .. } } => self.answer.push_str(delta),
            Item::Agent { event } => self.event(event, "", e.at),
            _ => {}
        }
    }

    /// One event at `at`; a subagent's (`/check-live` may run in one) with
    /// its calls' ids under its own (`scope`).
    fn event(&mut self, event: &Event, scope: &str, at: i64) {
        match event {
            Event::Sub { parent, event } => self.event(event, &format!("{scope}{parent}/"), at),
            Event::ToolStarted { id, tool } => {
                let id = &format!("{scope}{id}");
                match tool {
                    Tool::Edit { path, files, .. } if files.is_empty() => drop(self.edited.insert(path.clone())),
                    Tool::Edit { files, .. } => self.edited.extend(files.iter().map(|f| f.path.clone())),
                    Tool::Command { command, .. } if commits(command) => self.commits += 1,
                    _ => {}
                }
                if let Some(call) = call(tool) {
                    self.calls.insert(id.clone(), call);
                }
            }
            Event::ToolFinished { id, ok, .. } => {
                let Some(call) = self.calls.remove(&format!("{scope}{id}")) else { return };
                if !ok {
                    return;
                }
                match call {
                    Call::Start => self.open = Some((at, 0)),
                    Call::Bug => {
                        if let Some((_, bugs)) = &mut self.open {
                            *bugs += 1;
                        }
                    }
                    // A finish with no start seen started when it finished: nothing older counts.
                    Call::Finish(verdict) => {
                        let (started, bugs) = self.open.take().unwrap_or((at, 0));
                        self.runs.push(Run { started, at, verdict, bugs });
                    }
                }
            }
            _ => {}
        }
    }

    /// The journal at `path`, whole; one that cannot be read adds nothing.
    pub fn file(&mut self, path: &Path) {
        let Ok(file) = std::fs::File::open(path) else { return };
        for line in BufReader::new(file).lines().map_while(Result::ok) {
            if !line.contains(TOOL_EVENT) && !line.contains(USER) && !line.contains(TEXT) {
                continue;
            }
            if let Ok(e) = serde_json::from_str::<Entry>(&line) {
                self.entry(&e);
            }
        }
        // Each journal is a conversation of its own.
        self.open = None;
        self.calls.clear();
    }

    /// The latest run that started at `since` (ms) or later: one started
    /// before the last commit saw an older build.
    pub fn latest_since(&self, since: i64) -> Option<&Run> {
        self.runs.iter().filter(|r| r.started >= since).max_by_key(|r| r.at)
    }

    /// The latest run of all.
    pub fn latest(&self) -> Option<&Run> {
        self.runs.iter().max_by_key(|r| r.at)
    }
}

/// What a tool call is to a test session.
fn call(tool: &Tool) -> Option<Call> {
    let Tool::Other { input, .. } = tool else { return None };
    if tool.is_mcp("test_start") {
        Some(Call::Start)
    } else if tool.is_mcp("test_note") {
        (input.get("kind").and_then(|k| k.as_str()) == Some("bug")).then_some(Call::Bug)
    } else if tool.is_mcp("test_finish") {
        let said = |k: &str| input.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        // Its verdict, then its summary: what the test itself says was not checked counts ([`super::left`]).
        let (verdict, summary) = (said("verdict"), said("summary"));
        Some(Call::Finish(if summary.is_empty() { verdict } else { format!("{verdict}\n{summary}") }))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn started(at: i64, id: &str, tool: &str, input: serde_json::Value) -> Entry {
        let tool = Tool::Other { name: format!("nova · {tool}"), input };
        Entry { seq: 0, at, item: Item::Agent { event: Event::ToolStarted { id: id.into(), tool } } }
    }

    fn finished(at: i64, id: &str, ok: bool) -> Entry {
        Entry { seq: 0, at, item: Item::Agent { event: Event::ToolFinished { id: id.into(), ok, output: String::new() } } }
    }

    fn scan(entries: &[Entry]) -> Scan {
        let mut s = Scan::default();
        entries.iter().for_each(|e| s.entry(e));
        s
    }

    #[test]
    fn a_finished_test_session_counts_with_its_verdict_and_bugs() {
        let s = scan(&[
            started(1, "a", "test_start", json!({"goal": "x"})),
            finished(2, "a", true),
            started(3, "b", "test_note", json!({"kind": "bug", "text": "кнопка мёртвая"})),
            finished(4, "b", true),
            started(5, "c", "test_note", json!({"kind": "good", "text": "ок"})),
            finished(6, "c", true),
            started(7, "d", "test_finish", json!({"verdict": "Есть баг"})),
            finished(8, "d", true),
        ]);
        assert_eq!(s.runs, [Run { started: 2, at: 8, verdict: "Есть баг".into(), bugs: 1 }]);
        assert_eq!(s.latest_since(2).map(|r| r.at), Some(8));
        assert!(s.latest_since(5).is_none(), "a test started before the last commit saw an older build, though it finished after");
    }

    #[test]
    fn a_subagents_test_session_counts() {
        let inner = |e: Entry| match e.item {
            Item::Agent { event } => Entry { seq: 0, at: e.at, item: Item::Agent { event: Event::Sub { parent: "agent1".into(), event: Box::new(event) } } },
            other => Entry { seq: 0, at: e.at, item: other },
        };
        let s = scan(&[
            inner(started(1, "a", "test_start", json!({}))),
            inner(finished(2, "a", true)),
            inner(started(3, "b", "test_finish", json!({"verdict": "ок"}))),
            // The parent's own call of the same id is another call.
            finished(4, "b", true),
            inner(finished(5, "b", true)),
        ]);
        assert_eq!(s.runs, [Run { started: 2, at: 5, verdict: "ок".into(), bugs: 0 }]);
    }

    #[test]
    fn commits_made_by_commands_are_counted() {
        let cmd = |id: &str, c: &str| Entry {
            seq: 0,
            at: 1,
            item: Item::Agent { event: Event::ToolStarted { id: id.into(), tool: Tool::Command { command: c.into(), cwd: None } } },
        };
        let s = scan(&[cmd("a", "git status"), cmd("b", "git add -A && git commit -m x"), cmd("c", "cargo test")]);
        assert_eq!((s.commits, s.edited.len()), (1, 0));
        let quoted = "git -c user.name='demo' -c user.email=\"a b@c\" commit -m 'git status; echo x'";
        assert!(commits(quoted), "{quoted}");
        assert!(!commits("echo 'git commit; done'"), "words in quotes are no command");
        assert!(commits("git \\\n  -C /p \\\n  commit -m x"), "a command continued on the next lines");
        let long = "git -C /p -c user.name=X -c user.email=x@y -c commit.gpgsign=false --no-pager commit -m x";
        for c in ["git -C /p commit -qam x", "git -c user.name=C -c user.email=e commit -F -", "/usr/bin/git merge origin/main", "cd /p && git pull", long] {
            assert!(commits(c), "{c}");
        }
        for c in ["git log --oneline", "git status && cargo build", "echo commit", "git status; echo commit", "git log | grep merge", "git -C commit status"] {
            assert!(!commits(c), "{c}");
        }
    }

    #[test]
    fn a_failed_finish_or_mere_words_prove_nothing() {
        let s = scan(&[
            started(1, "a", "test_start", json!({})),
            finished(2, "a", true),
            started(3, "d", "test_finish", json!({"verdict": "ок"})),
            finished(4, "d", false),
        ]);
        assert!(s.runs.is_empty());
        let words = Entry { seq: 0, at: 5, item: Item::Agent { event: Event::Text { id: "t".into(), delta: "test_finish: проверено вживую".into() } } };
        assert!(scan(&[words]).runs.is_empty());
    }

    #[test]
    fn journals_are_read_from_files() {
        let dir = crate::journal::tests::scratch();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("7.jsonl");
        let edit = Tool::Edit { path: "a.rs".into(), diff: None, files: Vec::new() };
        let edit = Entry { seq: 0, at: 9, item: Item::Agent { event: Event::ToolStarted { id: "e".into(), tool: edit } } };
        let lines: Vec<String> = [edit, started(10, "a", "test_start", json!({})), finished(11, "a", true), started(12, "b", "test_finish", json!({"verdict": "Готово"})), finished(13, "b", true)]
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect();
        std::fs::write(&path, lines.join("\n") + "\n{broken\n").unwrap();
        let mut s = Scan::default();
        s.file(&path);
        s.file(&dir.join("none.jsonl"));
        assert_eq!(s.latest().map(|r| (r.at, r.verdict.as_str(), r.bugs)), Some((13, "Готово", 0)));
        assert_eq!(s.edited.iter().collect::<Vec<_>>(), ["a.rs"], "its edits are kept too");
    }

    #[test]
    fn the_services_messages_do_not_take_back_what_was_left() {
        let text = |at: i64, t: &str| Entry { seq: 0, at, item: Item::Agent { event: Event::Text { id: "t".into(), delta: t.into() } } };
        let user = |at: i64, source: Option<&str>| Entry {
            seq: 0,
            at,
            item: Item::User { relayed: false, aloud: None, delivery: None,
                text: "x".into(), attachments: Vec::new(), source: source.map(String::from), aside: None, reaction: None },
        };
        let s = scan(&[user(1, None), text(2, "Осталось за пользователем: выбрать срок"), user(3, Some("updates")), text(4, "[молчу]")]);
        assert!(s.answer.contains("Осталось за пользователем") && s.answer.contains("[молчу]"), "{}", s.answer);
        let s = scan(&[text(2, "Осталось за пользователем: выбрать срок"), user(3, None), text(4, "Готово")]);
        assert_eq!(s.answer, "Готово", "the person's message starts it anew");
    }
}
