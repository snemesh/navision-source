// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A CLI's own session read back whole as the Помощник's journal items, so a
//! session continued from the history shows what was said before it came
//! here: the user's messages, the agent's answers and thoughts, its tool
//! calls with their results, its plan.
//!
//! Each CLI's file is an adapter ([`super::HistorySource::transcript`]),
//! read as tolerantly as the listing: a line it does not understand is
//! skipped. Only the user's own words count as theirs: notes the CLI put
//! in (`<system-reminder>`, a task's news, a compacted summary) are not
//! shown. Every message of the user closes the turn before it, so the chat
//! draws the turns as it draws its own.
//!
//! Reading blocks on the disk and goes through the whole file (tens of
//! megabytes for a session of days): the service does it on a thread of its
//! own. What it keeps is bounded ([`OUTPUT_KEPT`], [`TEXT_KEPT`]).

pub(super) mod claude;
pub(super) mod codex;

use crate::words::agents as w;
use crate::{wire::Item, Event, Tool};
use serde_json::Value;

/// A tool's output kept of a session read back, in bytes: its start.
/// - Why: the journal keeps up to 64 KiB of each output and spills the rest
///   to a file of its own; a session of days has thousands of outputs, and
///   reading it back would copy them all a second time. The chat shows a
///   tool's output folded, its first lines.
/// - What it cuts: the end of a long output of a past turn. The CLI's own
///   file still has it whole, and the agent keeps it in its context.
/// - Who sees it: the user, opening a long output of an earlier turn,
///   with a line saying it was cut.
pub const OUTPUT_KEPT: usize = 8 * 1024;

/// Any other text kept of a session read back, in bytes: a message, a
/// thought, each text in a tool's input (`Write` with a whole file).
/// - Why: memory is bounded; a session of hundreds of megabytes of files
///   written would be held whole, then written to the journal.
/// - What it cuts: the end of a text longer than this — a huge paste, a
///   big file written. The CLI's own file still has it whole.
/// - Who sees it: the user, scrolling an earlier turn, with a line saying
///   it was cut.
pub const TEXT_KEPT: usize = 64 * 1024;

/// What a session held, in order: when each thing was said (Unix ms, 0
/// when the file does not say) and the journal's item for it.
#[derive(Debug, Default)]
pub struct Transcript {
    pub items: Vec<(i64, Item)>,
    /// A turn is open: the agent's answer to the latest message goes on.
    turn: bool,
    /// When the latest item was said: the time of a turn's end.
    last_at: i64,
}

impl Transcript {
    /// The user said `text`: the turn before ends.
    pub fn user(&mut self, at: i64, text: &str) {
        self.end();
        self.push(at, Item::user(shorten(text.trim().to_string(), TEXT_KEPT)));
        self.turn = true;
    }

    /// Something the agent did.
    pub fn agent(&mut self, at: i64, event: Event) {
        let event = match event {
            Event::ToolFinished { id, ok, output } => Event::ToolFinished { id, ok, output: shorten(output, OUTPUT_KEPT) },
            Event::Text { id, delta } => Event::Text { id, delta: shorten(delta, TEXT_KEPT) },
            Event::Thinking { id, delta } => Event::Thinking { id, delta: shorten(delta, TEXT_KEPT) },
            Event::ToolStarted { id, tool } => Event::ToolStarted { id, tool: bounded(tool) },
            other => other,
        };
        self.push(at, Item::Agent { event });
    }

    /// The items, the last turn ended.
    pub fn finish(mut self) -> Vec<(i64, Item)> {
        self.end();
        self.items
    }

    fn push(&mut self, at: i64, item: Item) {
        let at = if at > 0 { at } else { self.last_at };
        self.last_at = at;
        self.items.push((at, item));
    }

    fn end(&mut self) {
        if std::mem::take(&mut self.turn) {
            self.push(self.last_at, Item::Agent { event: Event::TurnFinished { ok: true, error: None } });
        }
    }
}

/// The user's own words in a message of theirs: the notes the CLI puts in
/// (`<system-reminder>` blocks, in front or after the words) dropped, a message another session
/// sent (`<cross-session-message name="…">`) said as from it; none when
/// all of it is the CLI's (a task's news, context, a command's echo).
pub fn users_words(text: &str) -> Option<String> {
    const NOTE: (&str, &str) = ("<system-reminder>", "</system-reminder>");
    const OTHER: (&str, &str) = ("<cross-session-message", "</cross-session-message>");
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, note)) = rest.split_once(NOTE.0) {
        kept.push_str(before);
        rest = note.split_once(NOTE.1).map_or("", |(_, after)| after);
    }
    kept.push_str(rest);
    let t = kept.trim_start();
    if let Some(rest) = t.strip_prefix(OTHER.0) {
        let (head, body) = rest.split_once('>')?;
        let body = body.split_once(OTHER.1).map_or(body, |(inside, _)| inside).trim();
        let name = head.split_once("name=\"").and_then(|(_, n)| n.split_once('"')).map_or("", |(n, _)| n);
        return (!body.is_empty()).then(|| w::from_session(name, body));
    }
    let echo = super::cli_note(t) || t.starts_with("Caveat:") || t.starts_with("[Request interrupted");
    (!t.trim().is_empty() && !echo).then(|| t.trim_end().to_string())
}

/// `tool`'s texts each cut to [`TEXT_KEPT`]; an edit's changes are bounded
/// where they are made (`DIFF_LIMIT`).
fn bounded(tool: Tool) -> Tool {
    match tool {
        Tool::Command { command, cwd } => Tool::Command { command: shorten(command, TEXT_KEPT), cwd },
        Tool::Other { name, mut input } => {
            cut_texts(&mut input);
            Tool::Other { name, input }
        }
        other => other,
    }
}

/// Every text in `v` cut to [`TEXT_KEPT`].
fn cut_texts(v: &mut Value) {
    match v {
        Value::String(s) if s.len() > TEXT_KEPT => *s = shorten(std::mem::take(s), TEXT_KEPT),
        Value::Array(items) => items.iter_mut().for_each(cut_texts),
        Value::Object(fields) => fields.values_mut().for_each(cut_texts),
        _ => {}
    }
}

/// `output` cut to `kept` bytes at a character's end.
fn shorten(mut output: String, kept: usize) -> String {
    if output.len() <= kept {
        return output;
    }
    let total = output.len();
    let mut end = kept;
    while !output.is_char_boundary(end) {
        end -= 1;
    }
    output.truncate(end);
    output.push_str(&w::more_kb((total - end).div_ceil(1024)));
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_users_message_ends_the_turn_before_and_notes_are_not_theirs() {
        let mut t = Transcript::default();
        t.agent(5, Event::Text { id: "a".into(), delta: "до".into() });
        t.user(10, " Привет ");
        t.agent(0, Event::Text { id: "m".into(), delta: "Здравствуйте".into() });
        t.user(20, "Ещё");
        let items = t.finish();
        let kinds: Vec<String> = items.iter().map(|(at, i)| format!("{at}:{}", serde_json::to_value(i).unwrap()["type"].as_str().unwrap())).collect();
        assert_eq!(kinds, ["5:agent", "10:user", "10:agent", "10:agent", "20:user", "20:agent"], "no end before the first message; an unknown time is the latest");
        assert_eq!(items[1].1, Item::user("Привет"));
        assert!(matches!(items[3].1, Item::Agent { event: Event::TurnFinished { ok: true, .. } }));
        assert_eq!(users_words("<system-reminder>x</system-reminder>"), None);
        assert_eq!(users_words("  "), None);
        assert_eq!(users_words("[Request interrupted by user]"), None);
        assert_eq!(users_words("<task-notification>…"), None);
        assert_eq!(users_words("<system-reminder>a</system-reminder>\n<system-reminder>b</system-reminder>\n\nПочини вход\n").as_deref(), Some("Почини вход"));
        assert_eq!(users_words("Почини\n<system-reminder>заметка</system-reminder>").as_deref(), Some("Почини"), "#493: a note after the words");
        assert_eq!(users_words("<div>не по центру</div>").as_deref(), Some("<div>не по центру</div>"), "#493: HTML is the user's");
        assert_eq!(users_words("<system-reminder>a</system-reminder>\n<cross-session-message from=\"l1\" name=\"Координатор\">\nПросмотрел — ок\n</cross-session-message>").as_deref(), Some("Сообщение от сессии «Координатор»:\nПросмотрел — ок"));
    }

    #[test]
    fn long_output_keeps_its_start_whole_characters() {
        let long = "я".repeat(OUTPUT_KEPT);
        let mut t = Transcript::default();
        t.agent(1, Event::ToolFinished { id: "t".into(), ok: true, output: long });
        let Item::Agent { event: Event::ToolFinished { output, .. } } = &t.items[0].1 else { panic!() };
        assert!(output.len() < OUTPUT_KEPT + 100 && output.ends_with("полностью в сессии CLI)"), "{}", &output[output.len() - 60..]);
        assert_eq!(shorten("коротко".into(), OUTPUT_KEPT), "коротко");
        // #493: the rest is bounded too.
        let huge = "ы".repeat(TEXT_KEPT);
        let mut t = Transcript::default();
        t.user(1, &huge);
        t.agent(1, Event::Text { id: "m".into(), delta: huge.clone() });
        t.agent(1, Event::ToolStarted { id: "w".into(), tool: Tool::Other { name: "Write".into(), input: serde_json::json!({"file_path": "a.rs", "content": huge}) } });
        for (_, item) in t.finish() {
            assert!(serde_json::to_string(&item).unwrap().len() < TEXT_KEPT + 300, "{}", serde_json::to_string(&item).unwrap().chars().take(80).collect::<String>());
        }
    }

    /// A real session read back, timed (`NOVA_PAST=<claude id> cargo test
    /// -p nova-agent real_past -- --ignored --nocapture`).
    #[test]
    #[ignore = "reads this machine's ~/.claude"]
    fn real_past() {
        let id = std::env::var("NOVA_PAST").unwrap_or_default();
        let t = std::time::Instant::now();
        let items = crate::history::History::of_user().transcript(crate::Provider::CLAUDE, &id).unwrap_or_default();
        let users = items.iter().filter(|(_, i)| matches!(i, Item::User { .. })).count();
        println!("{} items, {users} of the user, {:?}", items.len(), t.elapsed());
        for (_, i) in items.iter().filter(|(_, i)| matches!(i, Item::User { .. })).take(5) {
            println!("{}", serde_json::to_string(i).unwrap().chars().take(160).collect::<String>());
        }
    }
}
