// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Codex's sessions: `~/.codex/sessions/YYYY/MM/DD/rollout-…-<id>.jsonl`,
//! a line per item, and their names in `~/.codex/session_index.jsonl`
//! (`{id, thread_name, updated_at}`, the latest line of an id wins).
//!
//! The first line is the session's `session_meta`: `id`, `cwd`, `originator`
//! (`codex-tui` in a terminal, `codex_exec`, an editor's, `nova-agent` — the
//! Помощник's own), `git.branch`, `timestamp`. It carries the model's base
//! instructions too, tens of kilobytes: it is read as a stream and only the
//! fields above are kept. Without a name in the index the title is the
//! first message of the user that is no context the CLI put in
//! (`<environment_context>`, `<user_instructions>`, …). A thread a subagent
//! ran (`source.subagent`) is no session of the user's.

use super::{cli_note, first_line, read, time, HistorySource, Listing, Origin, Past, Watched};
use crate::Provider;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    io::BufReader,
    path::{Path, PathBuf},
};

pub struct CodexHistory {
    /// `~/.codex`.
    home: PathBuf,
    /// Names from the index, by thread id, as last listed.
    names: HashMap<String, String>,
}

impl CodexHistory {
    pub fn new(home: impl Into<PathBuf>) -> CodexHistory {
        CodexHistory { home: home.into(), names: HashMap::new() }
    }

    fn index(&self) -> PathBuf {
        self.home.join("session_index.jsonl")
    }
}

impl HistorySource for CodexHistory {
    fn provider(&self) -> Provider {
        Provider::CODEX
    }

    fn list(&mut self) -> Listing {
        let root = self.home.join("sessions");
        let mut listing = Listing { files: Vec::new(), watch: vec![Watched::Dir(root.clone()), Watched::File(self.index())] };
        // Year, month, day: the files are three folders down.
        let mut level = vec![root];
        for depth in 0..3 {
            let mut next = Vec::new();
            for dir in &level {
                let Ok(entries) = std::fs::read_dir(dir) else { continue };
                next.extend(entries.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()));
            }
            listing.watch.extend(next.iter().cloned().map(Watched::Dir));
            level = next;
            if depth == 2 {
                for dir in &level {
                    let Ok(entries) = std::fs::read_dir(dir) else { continue };
                    listing.files.extend(entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "jsonl")));
                }
            }
        }
        self.names = names(&self.index());
        listing
    }

    fn transcript(&self, path: &Path) -> Vec<(i64, crate::wire::Item)> {
        std::fs::File::open(path).map(|f| super::past::codex::transcript(f).finish()).unwrap_or_default()
    }

    fn read(&self, path: &Path) -> Option<Past> {
        let file = std::fs::File::open(path).ok()?;
        let first: MetaLine = serde_json::Deserializer::from_reader(BufReader::new(file)).into_iter().next()?.ok()?;
        if first.kind != "session_meta" || first.payload.id.is_empty() || first.payload.cwd.is_empty() {
            return None;
        }
        let meta = first.payload;
        if meta.source.get("subagent").is_some() {
            return None;
        }
        let started = time::parse(&meta.timestamp).or_else(|| time::parse(&first.timestamp)).unwrap_or(0);
        // The first message, else (past the head's window, behind long
        // instructions) the latest one at the end.
        let first = read::head(path).iter().find_map(prompt).map(first_line);
        let prompt = first.or_else(|| read::tail(path).iter().rev().find_map(prompt).map(first_line)).unwrap_or_default();
        Some(Past { provider: Provider::CODEX, id: meta.id, cwd: meta.cwd, title: prompt, started, updated: 0, branch: meta.git.and_then(|g| g.branch).filter(|b| !b.is_empty()), origin: origin(&meta.originator), named: false, filed: None, gone: false })
    }

    fn finish(&self, past: &mut Past) {
        if let Some(name) = self.names.get(&past.id) {
            (past.title, past.named) = (name.clone(), true);
        }
    }
}

#[derive(Deserialize)]
struct MetaLine {
    #[serde(rename = "type", default)]
    kind: String,
    #[serde(default)]
    timestamp: String,
    payload: Meta,
}

#[derive(Deserialize)]
struct Meta {
    #[serde(default)]
    id: String,
    #[serde(default)]
    cwd: String,
    #[serde(default)]
    originator: String,
    #[serde(default)]
    source: Value,
    #[serde(default)]
    timestamp: String,
    #[serde(default)]
    git: Option<Git>,
}

#[derive(Deserialize)]
struct Git {
    #[serde(default)]
    branch: Option<String>,
}

/// The names in the index, the latest of each id; lines that do not read
/// are passed over.
fn names(index: &Path) -> HashMap<String, String> {
    let Ok(file) = std::fs::File::open(index) else { return HashMap::new() };
    let mut out = HashMap::new();
    for line in read::stream(file) {
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        if let (Some(id), Some(name)) = (read::text(&v, "id"), read::text(&v, "thread_name")) {
            out.insert(id.to_string(), first_line(name));
        }
    }
    out
}

/// The user's own words in an item, if it is one: a user message that is
/// no context the CLI put in.
fn prompt(item: &Value) -> Option<&str> {
    let p = item.get("payload")?;
    let text = match (item.get("type")?.as_str()?, p.get("type")?.as_str()?) {
        ("event_msg", "user_message") => p.get("message")?.as_str()?,
        ("response_item", "message") if p.get("role")?.as_str()? == "user" => p.get("content")?.as_array()?.iter().find_map(|c| c.get("text")?.as_str())?,
        _ => return None,
    };
    let t = text.trim_start();
    (!t.is_empty() && !cli_note(t) && !agents_md(t)).then_some(text)
}

/// `text` is the `AGENTS.md` Codex puts in as a message of the user's.
pub(super) fn agents_md(text: &str) -> bool {
    text.trim_start().starts_with("# AGENTS.md")
}

/// Where `originator` says the session was started.
fn origin(originator: &str) -> Origin {
    let o = originator.to_ascii_lowercase();
    match o.as_str() {
        "nova-agent" => Origin::Nova,
        "codex-tui" | "codex_cli_rs" | "codex-cli" => Origin::Terminal,
        "codex_exec" => Origin::Sdk,
        _ if o.contains("desktop") || o.contains("app") => Origin::Desktop,
        _ if o.contains("vscode") || o.contains("jetbrains") || o.contains("ide") => Origin::Editor,
        _ => Origin::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta(id: &str, originator: &str, extra: &str) -> String {
        format!(r#"{{"timestamp":"2026-10-27T06:57:48.610Z","type":"session_meta","payload":{{"id":"{id}","timestamp":"2026-10-27T06:57:48.589Z","cwd":"/home/u/api","originator":"{originator}","source":"vscode","base_instructions":{{"text":"{}"}}{extra}}}}}"#, "You are Codex. ".repeat(8000))
    }

    #[test]
    fn a_terminal_thread_reads_past_its_long_instructions_and_takes_its_indexed_name() {
        let home = std::env::temp_dir().join(format!("nova-codex-history-{}", std::process::id()));
        let day = home.join("sessions/2026/10/27");
        std::fs::create_dir_all(&day).unwrap();
        let path = day.join("rollout-2026-10-27T07-57-48-t1.jsonl");
        let lines = [
            meta("t1", "codex-tui", r#","git":{"branch":"main"}"#),
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<environment_context>\n<cwd>/home/u/api</cwd>"}]}}"#.to_string(),
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Подключи микрофон"}]}}"#.to_string(),
        ];
        std::fs::write(&path, lines.join("\n") + "\n").unwrap();
        std::fs::write(day.join("notes.txt"), "").unwrap();
        let mut h = CodexHistory::new(&home);
        let listing = h.list();
        assert_eq!(listing.files, std::slice::from_ref(&path));
        assert!(listing.watch.contains(&Watched::Dir(day.clone())) && listing.watch.contains(&Watched::File(home.join("session_index.jsonl"))));
        let mut past = h.read(&path).unwrap();
        assert!(lines[0].len() as u64 > read::END, "the meta line is longer than a window");
        assert_eq!((past.id.as_str(), past.cwd.as_str(), past.branch.as_deref(), past.origin), ("t1", "/home/u/api", Some("main"), Origin::Terminal));
        assert_eq!(past.started, time::parse("2026-10-27T06:57:48.589Z").unwrap());
        // The first message is past the meta line's 120 KB, beyond the head window: the end has it.
        assert_eq!(past.title, "Подключи микрофон");
        // …but the index names it.
        // #493: neither a line that is no JSON nor one that is no UTF-8 ends the index.
        let index = ["{\"id\":\"t1\",\"thread_name\":\"Микрофон\"}\nbroken\n".as_bytes(), b"\xff\xfe\n", "{\"id\":\"t1\",\"thread_name\":\"Микрофон в NovaOS\"}\n".as_bytes()].concat();
        std::fs::write(home.join("session_index.jsonl"), index).unwrap();
        h.list();
        h.finish(&mut past);
        assert_eq!(past.title, "Микрофон в NovaOS", "the latest name of an id");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn prompts_skip_the_clis_context_and_subagents_are_no_sessions() {
        let dir = std::env::temp_dir().join(format!("nova-codex-skip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let short = |id: &str, extra: &str| format!(r#"{{"type":"session_meta","payload":{{"id":"{id}","cwd":"/p","originator":"nova-agent"{extra}}}}}"#);
        let h = CodexHistory::new(&dir);
        let ours = dir.join("a.jsonl");
        std::fs::write(&ours, short("a", "") + "\n" + r#"{"type":"event_msg","payload":{"type":"user_message","message":"Сделай отчёт"}}"#).unwrap();
        let past = h.read(&ours).unwrap();
        assert_eq!((past.title.as_str(), past.origin), ("Сделай отчёт", Origin::Nova));
        let sub = dir.join("b.jsonl");
        std::fs::write(&sub, short("b", r#","source":{"subagent":{"thread_spawn":{}}}"#)).unwrap();
        let not_meta = dir.join("c.jsonl");
        std::fs::write(&not_meta, r#"{"type":"turn_context","payload":{"cwd":"/p"}}"#).unwrap();
        let garbage = dir.join("d.jsonl");
        std::fs::write(&garbage, "\u{0}garbage").unwrap();
        for p in [sub, not_meta, garbage, dir.join("missing.jsonl")] {
            assert_eq!(h.read(&p), None, "{}", p.display());
        }
        assert_eq!(origin("codex_exec"), Origin::Sdk);
        assert_eq!(origin("Codex Desktop"), Origin::Desktop);
        assert_eq!(origin("codex_vscode"), Origin::Editor);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
