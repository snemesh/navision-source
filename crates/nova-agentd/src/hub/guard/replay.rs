// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The rules on recorded sessions, to count how often they speak on
//! ordinary work (`docs/TEST-PLAN.md` § 24.13): the service's own
//! journals (`~/.local/state/nova/agents/*.jsonl`, entries) and Claude
//! Code's (`~/.claude/projects/*/*.jsonl`, its `tool_use` blocks: Bash,
//! Edit, MultiEdit, Write). Each session is looked at as the guard looks at
//! one — a rule says a file once — and every warning is listed with its
//! words, to be judged by eye; quiet notes (the trusted base) are counted
//! apart. Journals whose path holds `$GUARD_SKIP` are left out (the
//! session that wrote the rules, whose tests are full of made-up keys).
//! Not run by `cargo test`:
//!
//! ```text
//! GUARD_REPLAY="$HOME/.local/state/nova/agents:$HOME/.claude/projects" GUARD_REPORT=/tmp/guard.md \
//!     cargo test --release -p nova-agentd replay_recorded_sessions -- --ignored --nocapture
//! ```

use super::rule::{self, Act, Scope};
use super::tcb::Tcb;
use nova_agent::{wire::Entry, wire::Item, ChangeKind, Event, FileDiff, Tool, DIFF_LIMIT};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// A step of a recorded session: where it ran and what it did.
struct Step {
    cwd: String,
    tool: Tool,
}

/// The steps of one line of a journal, whichever kind it is.
fn steps(line: &str, cwd: &mut String) -> Vec<Step> {
    if let Ok(entry) = serde_json::from_str::<Entry>(line) {
        let mut event = match entry.item {
            Item::Agent { event } => event,
            _ => return Vec::new(),
        };
        while let Event::Sub { event: inner, .. } = event {
            event = *inner;
        }
        return match event {
            Event::Started { cwd: c, .. } => {
                *cwd = c;
                Vec::new()
            }
            Event::ToolStarted { tool, .. } => vec![Step { cwd: cwd.clone(), tool }],
            _ => Vec::new(),
        };
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else { return Vec::new() };
    if let Some(c) = v.get("cwd").and_then(Value::as_str) {
        *cwd = c.to_string();
    }
    let blocks = v.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
    blocks.iter().filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use")).filter_map(|b| claude_tool(b.get("name")?.as_str()?, b.get("input")?)).map(|tool| Step { cwd: cwd.clone(), tool }).collect()
}

/// A Claude Code tool call as the common model has it.
fn claude_tool(name: &str, input: &Value) -> Option<Tool> {
    let s = |k: &str| input.get(k).and_then(Value::as_str).unwrap_or("");
    let path = s("file_path").to_string();
    match name {
        "Bash" => Some(Tool::Command { command: s("command").into(), cwd: None }),
        "Edit" => Some(Tool::Edit { files: vec![FileDiff::edits(&path, &[(s("old_string"), s("new_string"))], DIFF_LIMIT)], path, diff: None }),
        "MultiEdit" => {
            let edits: Vec<(&str, &str)> = input.get("edits")?.as_array()?.iter().map(|e| (e.get("old_string").and_then(Value::as_str).unwrap_or(""), e.get("new_string").and_then(Value::as_str).unwrap_or(""))).collect();
            Some(Tool::Edit { files: vec![FileDiff::edits(&path, &edits, DIFF_LIMIT)], path, diff: None })
        }
        "Write" => Some(Tool::Edit { files: vec![FileDiff::whole(&path, ChangeKind::Write, s("content"), DIFF_LIMIT)], path, diff: None }),
        _ => None,
    }
}

fn journals(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(dir) = std::fs::read_dir(root) else {
        if root.extension().is_some_and(|e| e == "jsonl") {
            out.push(root.into());
        }
        return;
    };
    for entry in dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            journals(&path, out);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            out.push(path);
        }
    }
}

#[test]
#[ignore = "reads the recorded sessions of this machine: run by hand (module docs)"]
fn replay_recorded_sessions() {
    let roots = std::env::var("GUARD_REPLAY").expect("GUARD_REPLAY: folders of journals, : between");
    let report = std::env::var("GUARD_REPORT").unwrap_or_else(|_| "guard-replay.md".into());
    let home = std::env::var("HOME").unwrap_or_default();
    let mut files = Vec::new();
    for root in roots.split(':').filter(|r| !r.is_empty()) {
        journals(Path::new(root), &mut files);
    }
    if let Some(skip) = std::env::var("GUARD_SKIP").ok().filter(|s| !s.is_empty()) {
        files.retain(|f| !f.to_string_lossy().contains(&skip));
    }
    let rules = rule::all();
    let scratch = rule::scratch(&home);
    // Whether a folder was there before a recorded step cannot be known
    // now: everything it made counts as made (the live guard looks).
    let fresh = |_: &str| false;
    let mut tcbs: HashMap<String, Option<Tcb>> = HashMap::new();
    let (mut sessions, mut commands, mut edits) = (0usize, 0usize, 0usize);
    let mut by_rule: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let mut quiet: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut warned_sessions = 0usize;
    for file in &files {
        let Ok(f) = std::fs::File::open(file) else { continue };
        sessions += 1;
        let mut told = HashSet::new();
        let mut made = HashSet::new();
        let mut warned_here = false;
        let mut cwd = String::from("/");
        for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
            for step in steps(&line, &mut cwd) {
                match &step.tool {
                    Tool::Command { .. } => commands += 1,
                    Tool::Edit { .. } => edits += 1,
                    _ => {}
                }
                let tcb = tcbs.entry(step.cwd.clone()).or_insert_with(|| Tcb::find(&step.cwd)).as_ref();
                for act in Act::of(&step.tool) {
                    match act {
                        Act::Command { line } => super::shell::made(line, &step.cwd, &home, &fresh, &mut made),
                        Act::Edit { file } if file.kind != ChangeKind::Update => {
                            made.insert(file.path.clone());
                        }
                        Act::Edit { .. } => {}
                    }
                }
                let scope = Scope { cwd: &step.cwd, folders: &[], home: &home, tcb, scratch: &scratch, made: &made };
                let mut hits = Vec::new();
                for act in Act::of(&step.tool) {
                    for r in &rules {
                        r.check(&act, &scope, &mut hits);
                    }
                }
                for hit in hits.into_iter().filter(|h| told.insert(h.key())) {
                    if hit.severity == nova_agent::guard::Severity::Note {
                        *quiet.entry(hit.rule).or_default() += 1;
                        continue;
                    }
                    warned_here = true;
                    let at = hit.path.as_deref().map_or(String::new(), |p| format!(" `{p}`"));
                    by_rule.entry(hit.rule).or_default().push(format!("{}{at} — `{}`", hit.title, hit.excerpt.replace('`', "'")));
                }
            }
        }
        warned_sessions += usize::from(warned_here);
    }
    let warned: usize = by_rule.values().map(Vec::len).sum();
    let mut out = std::fs::File::create(&report).expect("the report");
    let _ = writeln!(out, "# «Охрана» on recorded sessions\n\n{sessions} sessions, {commands} commands, {edits} file changes; {warned} warnings in {warned_sessions} sessions; quiet notes: {quiet:?}.\n");
    for (rule, hits) in &by_rule {
        let _ = writeln!(out, "## {rule} — {}\n", hits.len());
        for h in hits {
            let _ = writeln!(out, "- {h}");
        }
        let _ = writeln!(out);
    }
    println!("{sessions} sessions, {commands} commands, {edits} file changes; {warned} warnings in {warned_sessions} sessions; quiet notes {quiet:?} → {report}");
    for (rule, hits) in &by_rule {
        println!("  {rule}: {}", hits.len());
    }
}
