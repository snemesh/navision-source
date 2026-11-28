// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What Claude Code offers after `/`, as it says itself: the answer to our
//! `initialize` lists every command and skill with what it does
//! (`commands: [{name, description, argumentHint, builtin, aliases}]`), and
//! `init` names those that work only in its terminal
//! (`terminal_slash_commands`) and all it has (`slash_commands`). Told to
//! the window as [`Event::Commands`] once `init` came, and again only when
//! it changed. Seen in 2.1.319 (2026-11-12): 97 commands, the plugins'
//! skills as `engineering:code-review` with their bare name as an alias,
//! their description led by `(engineering) `.

use crate::{CliCommand, Event};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Commands {
    /// From the `initialize` answer.
    heard: Vec<CliCommand>,
    told: Option<Vec<CliCommand>>,
}

impl Commands {
    /// The answer to our `initialize` (its `response`).
    pub(super) fn hello(&mut self, response: &Value) {
        let Some(list) = response["response"]["commands"].as_array() else { return };
        self.heard = list.iter().filter_map(command).collect();
    }

    /// `init`: what it offers, when it is news.
    pub(super) fn init(&mut self, init: &Value) -> Option<Event> {
        let names = |key: &str| -> Option<Vec<String>> { Some(init[key].as_array()?.iter().filter_map(|n| n.as_str().map(String::from)).collect()) };
        let terminal = names("terminal_slash_commands").unwrap_or_default();
        let mut commands = self.heard.clone();
        // Named in `init` with no word on them (no `initialize` answer, or
        // one older than what loaded since): listed by their name alone.
        for name in names("slash_commands").unwrap_or_default().into_iter().filter(|n| !inner(n)) {
            if !commands.iter().any(|c| c.name == name || c.aliases.contains(&name)) {
                commands.push(CliCommand { name, about: String::new(), hint: String::new(), builtin: false, aliases: Vec::new(), terminal: false });
            }
        }
        if commands.is_empty() {
            return None;
        }
        for c in &mut commands {
            c.terminal = terminal.contains(&c.name);
        }
        if self.told.as_ref() == Some(&commands) {
            return None;
        }
        self.told = Some(commands.clone());
        Some(Event::Commands { commands })
    }
}

/// The CLI's own, not for anyone to type (`__remote-workflow`).
fn inner(name: &str) -> bool {
    name.starts_with("__")
}

fn command(c: &Value) -> Option<CliCommand> {
    let text = |k: &str| c[k].as_str().unwrap_or("").trim().to_string();
    let name = text("name");
    if name.is_empty() || inner(&name) {
        return None;
    }
    let aliases = c["aliases"].as_array().map(|a| a.iter().filter_map(|n| n.as_str().map(String::from)).collect()).unwrap_or_default();
    let builtin = c["builtin"].as_bool().unwrap_or(false);
    Some(CliCommand { about: text("description"), hint: text("argumentHint"), builtin, aliases, terminal: false, name })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The `initialize` answer and `init` as Claude Code 2.1.319 wrote them, cut short.
    fn hello() -> Value {
        json!({"subtype": "success", "request_id": "nova-init", "response": {"commands": [
            {"name": "engineering:code-review", "description": "(engineering) Review code changes", "argumentHint": "<PR URL>", "aliases": ["code-review"]},
            {"name": "simplify", "description": "Review the changed code for reuse", "argumentHint": "[<target>]", "builtin": true},
            {"name": "doctor", "description": "Health-check", "argumentHint": "", "builtin": true, "aliases": ["checkup"]},
            {"name": "docx", "description": "Use this skill whenever", "argumentHint": "", "aliases": ["anthropic-skills:docx"]},
            {"name": "__remote-workflow", "description": "internal", "argumentHint": "", "builtin": true}
        ]}})
    }

    #[test]
    fn the_cli_tells_what_it_offers_with_what_each_does() {
        let mut c = Commands::default();
        c.hello(&hello());
        let init = json!({"subtype": "init", "slash_commands": ["engineering:code-review", "simplify", "doctor", "docx", "check-live"], "terminal_slash_commands": ["doctor"]});
        let Some(Event::Commands { commands }) = c.init(&init) else { panic!("told") };
        let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["engineering:code-review", "simplify", "doctor", "docx", "check-live"], "the CLI's own internals left out");
        assert_eq!(commands[0].about, "(engineering) Review code changes");
        assert_eq!(commands[0].hint, "<PR URL>");
        assert!(commands[1].builtin && !commands[0].builtin);
        assert!(commands[2].terminal && !commands[1].terminal, "the terminal's own are marked");
        assert_eq!(commands[3].aliases, ["anthropic-skills:docx"]);
        assert_eq!(c.init(&init), None, "the same again is not news");
    }

    #[test]
    fn init_alone_still_lists_its_names() {
        let mut c = Commands::default();
        let Some(Event::Commands { commands }) = c.init(&json!({"slash_commands": ["compact", "mcp"]})) else { panic!("told") };
        assert_eq!(commands.len(), 2);
        assert_eq!(c.init(&json!({"model": "m"})), None, "an init without a list says nothing");
    }
}
