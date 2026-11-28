// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A conversation with one session of nova-agentd, printed as it streams:
//! the agent's text, its tools and their output, its questions (asked on
//! the terminal and answered to the service). `nova-ctl agent` shows
//! everything; the terminal's agent (`nova-ctl term`, [`Look::Terminal`])
//! shows the answer only, in Russian, with Markdown turned into colours.

use crate::term::markdown::Markdown;
use nova_agent::{
    client::Client,
    wire::{Entry, Item, Request},
    Decision, Event,
};
use std::{
    collections::HashSet,
    io::{self, BufRead, Write},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
};

/// An approval question waits for the user's line (Ctrl+C then leaves:
/// nothing else would end the read).
pub static ASKING: AtomicBool = AtomicBool::new(false);

/// The user stopped the turn (Ctrl+C): its end is no error to them.
pub static STOPPED: AtomicBool = AtomicBool::new(false);

/// How a conversation is printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// `nova-ctl agent`: every entry, as the journal has it.
    Full,
    /// Inside the user's shell: no echo of the message (the user typed it,
    /// and it carries the terminal's context), no model or limits lines.
    Terminal,
}

pub struct Chat {
    pub client: Client,
    pub id: u64,
    /// One turn, then leave.
    pub once: bool,
    pub look: Look,
    pub last_seq: u64,
    /// Entries before this one are history: no questions for them.
    pub live_from: u64,
    /// Approvals still waiting (from history).
    pub pending: HashSet<String>,
    thinking: Option<String>,
    mid_line: bool,
    markdown: Markdown,
}

impl Chat {
    pub fn new(client: Client, id: u64, once: bool, look: Look) -> Self {
        Self { client, id, once, look, last_seq: 0, live_from: 0, pending: HashSet::new(), thinking: None, mid_line: false, markdown: Markdown::default() }
    }

    pub fn run(&mut self, entries: &Receiver<(u64, Entry)>) -> Result<(), String> {
        for (_, entry) in entries {
            if !self.show(entry)? {
                break;
            }
        }
        if self.look == Look::Full {
            println!("\x1b[2msession {} goes on in nova-agentd: nova-ctl agent attach {}\x1b[0m", self.id, self.id);
        }
        Ok(())
    }

    /// Print an entry and act on it; false to leave.
    pub fn show(&mut self, entry: Entry) -> Result<bool, String> {
        let live = entry.seq >= self.live_from;
        let piece = entry.seq == self.last_seq;
        self.last_seq = entry.seq;
        let term = self.look == Look::Terminal;
        // Streamed text leaves the cursor mid-line; anything else starts a new one.
        let streamed = entry.item.piece().is_some();
        if !streamed && self.mid_line {
            print!("{}", self.markdown.finish());
            println!();
        }
        self.mid_line = streamed;
        match entry.item {
            Item::User { .. } if term => {}
            // The service's own words to a dispatcher: its tasks' progress.
            Item::User { text, source: Some(_), .. } => println!("\n\x1b[2;36m{text}\x1b[0m"),
            Item::User { text, attachments, source: None, aside, .. } => {
                println!("\n\x1b[1m> {}\x1b[0m", nova_agent::said::words(&text));
                if let Some(a) = aside {
                    println!("\x1b[2m  ↩ /btw: {}\x1b[0m", a.question);
                }
                for path in attachments {
                    println!("\x1b[2m  attached: {path}\x1b[0m");
                }
            }
            Item::Answered { decision, .. } => println!("\x1b[2m  {}\x1b[0m", answered(decision, term)),
            // The words that answered a server's question aloud.
            Item::Voiced { heard, .. } => println!("\x1b[2m  🎙 «{heard}»\x1b[0m"),
            // The quick voice's word while the agent thought: said aloud, not written.
            Item::Quick { text, .. } => println!("\n\x1b[2m  «{text}»\x1b[0m"),
            Item::Unheard { text, .. } => println!("\n\x1b[2m  (не услышано: {text})\x1b[0m"),
            // Said near the microphone to someone else: the agent was never told it (#1771).
            Item::Aside { text, .. } => println!("\n\x1b[2;9m  {text}\x1b[0m\x1b[2m  (не вам)\x1b[0m"),
            // A talk with the chat's voice: what the person said, and what the voice answered.
            Item::Voice { text, answer: false } => println!("\n\x1b[1m> {text}\x1b[0m"),
            Item::Voice { text, answer: true } => println!("\n{text}"),
            Item::Autopilot { note } => println!("\n\x1b[2;33m  ⚡ {}\x1b[0m", nova_brain::autopilot::line(&note)),
            Item::Handoff { handed } => println!("\n\x1b[2m  ── {} · {}/{} ──\x1b[0m", handed.to_name(), handed.kept, handed.total),
            Item::Guard { finding } => {
                let at = finding.path.as_deref().map_or(String::new(), |p| format!(" — {p}"));
                println!("\x1b[33m  ⚠ Охрана: {}{at}\x1b[0m", finding.title);
            }
            Item::Agent { event } => match event {
                Event::Started { .. } | Event::Limits(_) if term => {}
                Event::Started { model, .. } => println!("\x1b[2m● {model}\x1b[0m"),
                Event::TurnStarted => {}
                Event::Text { delta, .. } => {
                    if term {
                        print!("{}", self.markdown.push(&delta));
                    } else {
                        print!("{delta}");
                    }
                    let _ = io::stdout().flush();
                }
                Event::Thinking { id, delta } => {
                    if !piece && self.thinking.as_ref() != Some(&id) {
                        println!("\x1b[2m… {}\x1b[0m", if term { "думаю" } else { "thinking" });
                        self.thinking = Some(id);
                    }
                    if !delta.is_empty() && !term {
                        print!("\x1b[2m{delta}\x1b[0m");
                    }
                    // The thinking line is a line of its own.
                    self.mid_line &= !term;
                }
                Event::ToolStarted { tool, .. } => println!("\x1b[36m▸ {}\x1b[0m", tool.summary()),
                Event::ToolOutput { delta, .. } => {
                    print!("\x1b[2m{delta}\x1b[0m");
                    let _ = io::stdout().flush();
                }
                Event::ToolFinished { ok, output, .. } => {
                    let first = output.lines().next().unwrap_or("");
                    if ok {
                        println!("\x1b[32m  ✓\x1b[0m \x1b[2m{first}\x1b[0m");
                    } else {
                        println!("\x1b[31m  ✗ {first}\x1b[0m");
                    }
                }
                Event::Approval(a) => {
                    if live || self.pending.contains(&a.id) {
                        let reason = a.reason.as_deref().map(|r| format!(" ({r})")).unwrap_or_default();
                        let question = if term {
                            format!("\x1b[33m? Разрешить {}{reason}?  [Enter/д — да, с — на всю сессию, н — нет]: \x1b[0m", a.tool.summary())
                        } else {
                            format!("\x1b[33m? Allow {}{reason}  [y]es / [s]ession / [n]o: \x1b[0m", a.tool.summary())
                        };
                        ASKING.store(true, Ordering::SeqCst);
                        let answer = ask(&question);
                        ASKING.store(false, Ordering::SeqCst);
                        let decision = decision(answer.as_deref(), term);
                        self.pending.remove(&a.id);
                        if let Err(err) = self.client.request(&Request::Answer { id: self.id, approval: a.id, decision }) {
                            println!("\x1b[2m  {err}\x1b[0m");
                        }
                    } else {
                        println!("\x1b[33m? {}\x1b[0m", a.tool.summary());
                    }
                }
                Event::Limits(l) => println!("\x1b[2m  limit {:.0}% ({})\x1b[0m", l.used_percent, l.window),
                Event::Limited { resets_at } => match resets_at {
                    Some(at) => println!("\x1b[2m  stopped by the limit; it resets at {at} (unix)\x1b[0m"),
                    None => println!("\x1b[2m  stopped by the limit\x1b[0m"),
                },
                // The service goes on in a new session and never journals it.
                Event::Lost { session } => println!("\x1b[2m  session {session} lost; going on in a new one\x1b[0m"),
                Event::TurnFinished { ok, error } => {
                    if !ok {
                        let error = error.unwrap_or_default();
                        if term && STOPPED.swap(false, Ordering::SeqCst) {
                            println!("\x1b[2mостановлено\x1b[0m");
                        } else if term {
                            println!("\x1b[31mход прерван: {error}\x1b[0m");
                        } else {
                            println!("\x1b[31mturn ended: {error}\x1b[0m");
                        }
                    }
                    if live {
                        return self.next();
                    }
                }
                Event::Error(err) => println!("\x1b[31m! {err}\x1b[0m"),
                Event::Mended { text, .. } => println!("\x1b[2m{text}\x1b[0m"),
                Event::Plan { items } => {
                    let p = nova_agent::Progress::of(&items);
                    println!("\x1b[36m▸ {} {}/{}\x1b[0m", if term { "план" } else { "plan" }, p.done, p.total);
                    for item in items {
                        let mark = match item.status {
                            nova_agent::PlanStatus::Done => "\x1b[32m✓\x1b[0m",
                            nova_agent::PlanStatus::InProgress => "\x1b[35m●\x1b[0m",
                            nova_agent::PlanStatus::Pending => "\x1b[2m○\x1b[0m",
                        };
                        println!("  {mark} {}", item.text);
                    }
                }
                // A subagent's steps, set in under its call; the rest quietly.
                Event::Sub { event, .. } => {
                    if let Event::ToolStarted { tool, .. } = *event {
                        println!("\x1b[2;36m    ↳ {}\x1b[0m", tool.summary());
                    }
                }
                Event::Job(job) => println!("\x1b[2m  {} {}: {:?}\x1b[0m", if term { "задача" } else { "job" }, job.title, job.state),
                Event::Mode { mode } => println!("\x1b[2m  {} {mode:?}\x1b[0m", if term { "режим" } else { "mode" }),
                Event::Checkpoint { .. } | Event::Context(_) | Event::Compacted | Event::Mcp { .. } => {}
                Event::Commands { .. } | Event::McpDone { .. } => {}
                Event::Installed(i) => println!("\x1b[33m  ⚠ {} «{}» в обход «Настроить»: {}\x1b[0m", i.kind, i.name, i.verdict),
                // Kept by the service, never journaled: a message written there comes as the user's.
                Event::Published(_) | Event::RemoteDown(_) | Event::Bridged { .. } | Event::Instructed(_) => {}
                Event::Withdrawn { .. } => println!("\x1b[2m  (ответили в Claude)\x1b[0m"),
                Event::Dropped { .. } => println!("\x1b[2m  (агент бросил это сообщение недописанным)\x1b[0m"),
                Event::Stalled => {
                    let said = if term { "нет вестей от агента, и команд под ним нет" } else { "no progress from the agent, and no command runs" };
                    println!("\x1b[33m  {said}\x1b[0m");
                }
                Event::Shots { shots, .. } => {
                    for shot in shots {
                        println!("\x1b[2m  🖼 {}\x1b[0m", shot.path);
                    }
                }
                Event::Rewound(r) => println!("\x1b[2m  {} {}{}\x1b[0m", if r.dry { "rewind?" } else { "rewound" }, r.files.len(), r.error.map(|e| format!(": {e}")).unwrap_or_default()),
                Event::Exited { .. } if term => {}
                Event::Exited { code } => println!("\x1b[2m(agent stopped{})\x1b[0m", code.map(|c| format!(", code {c}")).unwrap_or_default()),
            },
        }
        Ok(true)
    }

    /// The turn is over: the next message, or leave.
    pub fn next(&mut self) -> Result<bool, String> {
        if self.once {
            return Ok(false);
        }
        match ask("> ").filter(|l| !l.trim().is_empty()) {
            Some(text) => self.client.request(&Request::say(self.id, text)).map(|_| true).map_err(|e| e.to_string()),
            None => Ok(false),
        }
    }
}

/// The answer to an approval question. In the terminal Enter allows (the
/// user asked for the work a moment ago); `nova-ctl agent` wants a word.
fn decision(answer: Option<&str>, term: bool) -> Decision {
    match answer.map(str::to_lowercase).as_deref() {
        Some("y" | "yes" | "д" | "да") => Decision::Allow,
        Some("") if term => Decision::Allow,
        Some("s" | "session" | "с" | "сессия") => Decision::AllowSession,
        _ => Decision::Deny,
    }
}

fn answered(d: Decision, term: bool) -> &'static str {
    match (d, term) {
        (Decision::Allow, false) => "allowed",
        (Decision::AllowSession, false) => "allowed for the session",
        (Decision::Deny, false) => "denied",
        (Decision::Allow, true) => "разрешено",
        (Decision::AllowSession, true) => "разрешено до конца сессии",
        (Decision::Deny, true) => "запрещено",
    }
}

/// A line from the terminal, trimmed; `None` at end of input.
pub fn ask(prompt: &str) -> Option<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().lock().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_allows_in_the_terminal_only() {
        assert_eq!(decision(Some(""), true), Decision::Allow);
        assert_eq!(decision(Some(""), false), Decision::Deny);
        assert_eq!(decision(Some("Да"), true), Decision::Allow);
        assert_eq!(decision(Some("с"), true), Decision::AllowSession);
        assert_eq!(decision(Some("н"), true), Decision::Deny);
        assert_eq!(decision(None, true), Decision::Deny, "end of input denies");
    }
}
