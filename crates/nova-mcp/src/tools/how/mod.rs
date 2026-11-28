// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! `how_to`: a task in the user's words → the ready call that does it, so
//! the agent does not look for it with its eyes. Everything NovaOS can do
//! is already a command with a name or a setting by name; this is the map
//! from words to them:
//!
//! - [`map.txt`](map.txt): tasks NovaOS knows, written by hand (a new tool
//!   or switch → a line there; the tests check what it names exists).
//! - [`Live`]: what is on this desktop now — installed apps, shortcuts,
//!   the places of the shell's chrome with their words.
//! - [`score`]: how well the words fit.

pub mod score;

use super::{text, Tool, ToolSet};
use crate::host::{connect, nova};
use serde_json::Value;

/// A task and the call that does it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// Ways to say it, each already in [`score::words`].
    pub phrases: Vec<Vec<String>>,
    /// `tool {json}`, with `ON` and `N` to fill in.
    pub call: String,
    pub note: String,
}

impl Entry {
    fn new(phrases: &[&str], call: String, note: String) -> Self {
        Self { phrases: phrases.iter().map(|p| score::words(p)).filter(|p| !p.is_empty()).collect(), call, note }
    }

    /// The tool the call names.
    pub fn tool(&self) -> &str {
        self.call.split_whitespace().next().unwrap_or("")
    }
}

const MAP: &str = include_str!("map.txt");

/// The hand-written map.
pub fn map() -> Vec<Entry> {
    MAP.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let mut parts = l.splitn(3, '|').map(str::trim);
            let (words, call, note) = (parts.next()?, parts.next()?, parts.next().unwrap_or(""));
            Some(Entry::new(&words.split(',').collect::<Vec<_>>(), call.to_string(), note.to_string()))
        })
        .collect()
}

/// What is on this desktop now and has words to be found by.
pub trait Live: Send + Sync {
    fn entries(&self) -> Vec<Entry>;
}

/// NovaOS's apps, shortcuts and chrome, asked on each call (a few
/// requests on the control socket; nothing is kept between calls).
pub struct Nova;

impl Live for Nova {
    fn entries(&self) -> Vec<Entry> {
        let Ok(mut c) = connect() else { return Vec::new() };
        let mut out = Vec::new();
        if let Ok(apps) = c.apps() {
            out.extend(apps.into_iter().map(|a| Entry::new(&[a.as_str()], format!("launch_app {}", json(&[("name", &a)])), "an installed app".into())));
        }
        if let Ok(keys) = c.shortcuts() {
            out.extend(keys.into_iter().filter_map(|k| {
                let chord = k.chords.first()?.clone();
                let call = format!("press_keys {}", json(&[("combo", &chord)]));
                Some(Entry::new(&[k.label.as_str(), k.action.replace('_', " ").as_str()], call, format!("the shortcut «{}»", k.label)))
            }));
        }
        if let Ok(hits) = c.shell_hits().map_err(nova) {
            out.extend(hits.into_iter().filter(|h| !h.label.trim().is_empty() && !h.role.is_empty()).map(|h| {
                let call = format!("ui_act {}", json(&[("text", &h.label), ("role", &h.role)]));
                Entry::new(&[h.label.as_str()], call, format!("the {} «{}» of the chrome, on screen now", h.role, h.label))
            }));
        }
        out
    }
}

fn json(pairs: &[(&str, &str)]) -> String {
    Value::Object(pairs.iter().map(|(k, v)| (k.to_string(), Value::String(v.to_string()))).collect()).to_string()
}

/// A call ready for the task: `ON` and `N` (as values: `": ON"`) filled
/// in from its words.
fn ready(e: &Entry, task: &[String], phrase: &[String]) -> String {
    let on = if score::off(task, phrase) { "false" } else { "true" };
    let mut call = e.call.replace(": ON", &format!(": {on}"));
    if let Some(n) = score::number(task) {
        call = call.replace(": N", &format!(": {n}"));
    }
    call
}

/// What a general call (`launch_app {"name": "<name>"}`) gives up to a
/// call for the very thing named (`Telegram`): half a word found.
const GENERAL: u32 = 50;

/// Answers shown at most.
const SHOWN: usize = 4;

/// The calls that fit `task` best, from `entries`.
pub fn answer(task: &str, entries: &[Entry]) -> String {
    let words = score::words(task);
    let mut found: Vec<(u32, String, &Entry)> = entries
        .iter()
        .filter_map(|e| {
            let (s, phrase) = e.phrases.iter().filter_map(|p| score::fit(&words, p).map(|s| (s, p))).max_by_key(|(s, _)| *s)?;
            // A call with a blank to fill is the general way: the very thing named goes first.
            let s = if e.call.contains('<') { s.saturating_sub(GENERAL) } else { s };
            Some((s, ready(e, &words, phrase), e))
        })
        .collect();
    found.sort_by_key(|(s, _, _)| std::cmp::Reverse(*s));
    found.dedup_by(|a, b| a.1 == b.1);
    let Some((best, _, _)) = found.first() else {
        return format!("No ready call for «{task}». Look in the window: ui_find (ui_act acts on what it finds), or settings(section) for Settings as data.");
    };
    // Only the ones near the best: a weaker match is noise («включить» alone fits many).
    let near: Vec<_> = found.iter().filter(|(s, _, _)| s * 4 >= best * 3).take(SHOWN).collect();
    let mut out = String::new();
    for (i, (_, call, e)) in near.iter().enumerate() {
        out.push_str(if i == 0 { "Call: " } else { "Or: " });
        out.push_str(call);
        if !e.note.is_empty() {
            out.push_str(&format!("  — {}", e.note));
        }
        out.push('\n');
    }
    if near.iter().any(|(_, c, _)| c.contains(": N") || c.contains("<")) {
        out.push_str("Put in what N or <…> stands for.\n");
    }
    out
}

pub struct How {
    live: Box<dyn Live>,
    map: Vec<Entry>,
}

impl How {
    pub fn new(live: Box<dyn Live>) -> Self {
        Self { live, map: map() }
    }

    pub fn nova() -> Self {
        Self::new(Box::new(Nova))
    }
}

impl ToolSet for How {
    fn tools(&self) -> Vec<Value> {
        vec![Tool::new(
            "how_to",
            "The ready call for a task on NovaOS, in the user's words (Russian or English): «включить ночной режим», \
             «тёмная тема», «громкость 30», «открыть терминал», «закрыть окно», «нажать Сохранить». Answers with the tool \
             and its arguments — turned on or off and the number as the words say — from a map of what NovaOS can do, its \
             installed apps, shortcuts and the chrome on screen now. Ask it first: one call instead of looking with your eyes.",
        )
        .arg("task", "string", "What to do, in words")
        .read_only()
        .json()]
    }

    fn call(&self, name: &str, args: &Value) -> Option<Result<Vec<Value>, String>> {
        if name != "how_to" {
            return None;
        }
        let Some(task) = args["task"].as_str().filter(|t| !t.trim().is_empty()) else { return Some(Err("task must be text: what to do".into())) };
        let mut entries = self.map.clone();
        entries.extend(self.live.entries());
        Some(Ok(vec![text(answer(task, &entries))]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;
    impl Live for Nothing {
        fn entries(&self) -> Vec<Entry> {
            Vec::new()
        }
    }

    fn ask(task: &str) -> String {
        answer(task, &map())
    }

    fn first(task: &str) -> String {
        ask(task).lines().next().unwrap_or("").to_string()
    }

    #[test]
    fn everyday_tasks_get_their_call() {
        assert_eq!(ask("включить ночной режим"), "Call: set_system {\"night\": true}\n", "one call, no noise");
        assert_eq!(first("Выключи ночной режим"), "Call: set_system {\"night\": false}");
        assert!(first("поставь тёмную тему").starts_with("Call: set_look {\"theme\": \"dark\"}"), "{}", ask("поставь тёмную тему"));
        assert!(first("громкость 30").starts_with("Call: set_system {\"volume\": 30}"), "{}", ask("громкость 30"));
        assert_eq!(first("выключи звук"), "Call: set_system {\"mute\": true}");
        assert_eq!(first("включи звук"), "Call: set_system {\"mute\": false}");
        assert!(first("turn off wifi").starts_with("Call: set_system {\"wifi\": false}"), "{}", ask("turn off wifi"));
        assert!(first("открой терминал").starts_with("Call: run {\"command\": \"terminal\"}"), "{}", ask("открой терминал"));
        assert!(first("открой сайт example.com").starts_with("Call: browser_open"), "{}", ask("открой сайт example.com"));
        assert!(first("естественная прокрутка").contains("natural_scroll"), "{}", ask("естественная прокрутка"));
        assert!(ask("квантовая хромодинамика").starts_with("No ready call"));
    }

    #[test]
    fn what_is_on_the_desktop_is_found_too() {
        let mut live = map();
        live.push(Entry::new(&["Telegram Desktop"], "launch_app {\"name\":\"Telegram Desktop\"}".into(), "an installed app".into()));
        assert!(answer("запусти telegram", &live).starts_with("Call: launch_app {\"name\":\"Telegram Desktop\"}"), "{}", answer("запусти telegram", &live));
        assert_eq!(json(&[("name", "a\"b")]), "{\"name\":\"a\\\"b\"}");
    }

    #[test]
    fn every_line_of_the_map_names_a_tool_there_is_and_a_switch_there_is() {
        let tools = crate::tools::Registry::nova().tools();
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        let change = tools.iter().find(|t| t["name"] == "change_setting").unwrap();
        let switches = change["inputSchema"]["properties"]["switch"]["description"].as_str().unwrap();
        let entries = map();
        assert!(entries.len() > 60, "the map is read: {}", entries.len());
        for e in &entries {
            assert!(names.contains(&e.tool()), "the map names no tool there is: {}", e.call);
            let args = e.call[e.tool().len()..].trim().replace(": ON", ": true").replace(": N", ": 1");
            let v: Value = serde_json::from_str(&args).unwrap_or_else(|err| panic!("{}: {err}", e.call));
            if let Some(s) = v["switch"].as_str() {
                assert!(switches.contains(s), "no switch {s}");
            }
            assert!(!e.phrases.is_empty(), "{}", e.call);
        }
        let how = How::new(Box::new(Nothing));
        assert!(how.call("how_to", &serde_json::json!({ "task": " " })).unwrap().is_err());
    }
}
