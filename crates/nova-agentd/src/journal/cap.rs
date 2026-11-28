// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Long tool output: the whole of it goes to a file, the journal keeps its
//! start and end and a line that names the file.
//!
//! Output past [`LIMIT`] bytes is cut to the first and the last [`KEEP`]
//! bytes, with a marker in between saying how much was left out and where
//! the full text is (`<state>/<session>/out/<tool>.log`).
//!
//! Other big items (what the user said, a tool's input such as the content
//! of a file being written) are cut to [`ITEM_LIMIT`] with a marker
//! ([`item`]): the agent's own session has them whole, the journal is for
//! reading the chat.

use nova_agent::{wire::Item, Event, Tool};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Output up to this long stays in the journal as it is.
pub const LIMIT: usize = 64 * 1024;
/// How much of the start and of the end is kept of a longer one.
pub const KEEP: usize = 32 * 1024;
/// A user message or a tool's input longer than this is cut ([`item`]).
pub const ITEM_LIMIT: usize = 256 * 1024;

/// Streamed output that went past [`LIMIT`]: the rest goes to `path`, and
/// only the start and the latest end are kept here.
pub struct Spill {
    pub path: PathBuf,
    head: String,
    /// Output after the start, its latest end only.
    tail: String,
    total: usize,
}

impl Spill {
    /// `all`: the output so far, already longer than [`LIMIT`]; `sent`: how
    /// much of it the clients already have. The start kept is what they
    /// have, at least [`KEEP`] bytes, so the live chat and the journal read
    /// back show the same text.
    pub fn new(path: PathBuf, all: &str, sent: usize) -> Spill {
        let head = if sent > KEEP && all.is_char_boundary(sent) { &all[..sent] } else { head(all) };
        let after = &all[head.len()..];
        Spill { head: head.into(), tail: tail(after).into(), total: all.len(), path }
    }

    /// The start that is kept.
    pub fn head(&self) -> &str {
        &self.head
    }

    pub fn more(&mut self, piece: &str) {
        self.total += piece.len();
        self.tail.push_str(piece);
        if self.tail.len() > 2 * KEEP {
            let cut = self.tail.len() - tail(&self.tail).len();
            self.tail.drain(..cut);
        }
    }

    /// What follows the start: the marker and the end.
    pub fn rest(&self) -> String {
        let tail = tail(&self.tail);
        format!("{}{tail}", marker(self.total - self.head.len() - tail.len(), &self.path))
    }
}

/// `text` cut to its start, a marker and its end, when it is longer than
/// [`LIMIT`]; the full text is to be written to `path`.
pub fn cut(text: &str, path: &Path) -> Option<String> {
    (text.len() > LIMIT).then(|| {
        let (head, tail) = (head(text), tail(text));
        format!("{head}{}{tail}", marker(text.len() - head.len() - tail.len(), path))
    })
}

/// The file for the full output of tool `id` in the session's `out` folder:
/// the id with anything but letters, digits, `-` and `_` replaced.
pub fn file_name(id: &str) -> String {
    let name: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("{}.log", if name.is_empty() { "tool" } else { &name })
}

/// Cut the big texts of `item` (a user message, a tool's input) to
/// [`ITEM_LIMIT`]. Streamed pieces and finished tools' output are left to
/// [`Spill`] and [`cut`].
pub fn item(item: &mut Item) {
    match item {
        Item::User { text, .. } => shorten(text),
        Item::Agent { event } => own(event, false),
        _ => {}
    }
}

/// The same for an event, and for what a subagent did (`sub`) all the way
/// in: its pieces are entries of their own, never joined and so never
/// spilled, so a piece is cut here too.
fn own(event: &mut Event, sub: bool) {
    match event {
        Event::ToolStarted { tool, .. } => shorten_tool(tool),
        Event::Approval(approval) => shorten_tool(&mut approval.tool),
        Event::Plan { items } => items.iter_mut().for_each(|i| shorten(&mut i.text)),
        Event::Sub { event, .. } => own(event, true),
        Event::Text { delta, .. } | Event::Thinking { delta, .. } | Event::ToolOutput { delta, .. } if sub => shorten(delta),
        _ => {}
    }
}

fn shorten_tool(tool: &mut Tool) {
    match tool {
        Tool::Command { command, .. } => shorten(command),
        // The files' hunks are bounded where they are made (DIFF_LIMIT).
        Tool::Edit { path, diff, .. } => {
            shorten(path);
            if let Some(diff) = diff {
                shorten(diff);
            }
        }
        Tool::Read { path } => shorten(path),
        Tool::Search { query } | Tool::Web { query } => shorten(query),
        Tool::Other { input, .. } => {
            let mut text = input.to_string();
            if text.len() > ITEM_LIMIT {
                shorten(&mut text);
                *input = Value::String(text);
            }
        }
    }
}

/// `text` cut to its first [`ITEM_LIMIT`] bytes and a marker.
fn shorten(text: &mut String) {
    if text.len() <= ITEM_LIMIT {
        return;
    }
    let mut end = ITEM_LIMIT;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let omitted = text.len() - end;
    text.truncate(end);
    text.push_str(&format!("\n{}", crate::words::chat::cut(omitted.div_ceil(1024))));
}

fn marker(omitted: usize, path: &Path) -> String {
    format!("\n{}\n", crate::words::chat::cut_kept(omitted.div_ceil(1024), &path.display()))
}

/// The first [`KEEP`] bytes, cut at a character boundary.
fn head(s: &str) -> &str {
    let mut end = KEEP.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// The last [`KEEP`] bytes, cut at a character boundary.
fn tail(s: &str) -> &str {
    let mut start = s.len().saturating_sub(KEEP);
    while !s.is_char_boundary(start) {
        start += 1;
    }
    &s[start..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_output_is_kept_and_long_output_keeps_both_ends() {
        let path = Path::new("/s/1/out/t.log");
        assert_eq!(cut("short", path), None);
        let long = format!("{}{}{}", "а".repeat(KEEP), "x".repeat(LIMIT), "я".repeat(KEEP));
        let short = cut(&long, path).unwrap();
        assert!(short.starts_with(&"а".repeat(KEEP / 2)) && short.ends_with(&"я".repeat(KEEP / 2)), "cut at character boundaries");
        assert!(short.contains("пропущено 128 КБ; весь вывод: /s/1/out/t.log"));
        assert!(short.len() < LIMIT + 200);
    }

    #[test]
    fn a_spill_keeps_the_start_and_the_latest_end() {
        let mut spill = Spill::new("/o.log".into(), &"h".repeat(LIMIT + 1), 0);
        for _ in 0..10 {
            spill.more(&"m".repeat(KEEP));
        }
        spill.more("THE END");
        assert_eq!(spill.head(), "h".repeat(KEEP));
        let rest = spill.rest();
        assert!(rest.ends_with("mTHE END") && rest.len() < KEEP + 100);
        assert!(rest.contains(&format!("пропущено {} КБ", (LIMIT + 1 + 10 * KEEP + 7 - 2 * KEEP).div_ceil(1024))));
        assert_eq!(file_name("call/../x y"), "call____x_y.log");
    }

    #[test]
    fn a_spill_keeps_what_the_clients_already_have_and_never_repeats_it() {
        let sent = KEEP + 1000;
        let after = "b".repeat(LIMIT - sent + 10);
        let spill = Spill::new("/o.log".into(), &format!("{}{after}", "a".repeat(sent)), sent);
        assert_eq!(spill.head(), "a".repeat(sent));
        let rest = spill.rest();
        assert!(rest.ends_with(&after) && !rest.contains('a'), "the end holds only what came after the start");
        assert!(rest.contains("пропущено 0 КБ"), "{rest}");
    }

    #[test]
    fn big_user_messages_and_tool_inputs_are_cut() {
        let big = "ж".repeat(ITEM_LIMIT);
        let mut user = Item::user(big.clone());
        item(&mut user);
        let Item::User { text, .. } = &user else { panic!() };
        assert!(text.len() < ITEM_LIMIT + 100 && text.ends_with("пропущено 256 КБ …]"));
        let mut write = Item::Agent { event: Event::ToolStarted { id: "t".into(), tool: Tool::Other { name: "Write".into(), input: serde_json::json!({ "content": big }) } } };
        item(&mut write);
        let Item::Agent { event: Event::ToolStarted { tool: Tool::Other { input: Value::String(input), .. }, .. } } = &write else { panic!("{write:?}") };
        assert!(input.starts_with("{\"content\":\"жж") && input.len() < ITEM_LIMIT + 100);
        let mut small = Item::Agent { event: Event::ToolStarted { id: "t".into(), tool: Tool::Command { command: "ls".into(), cwd: None } } };
        let before = small.clone();
        item(&mut small);
        assert_eq!(small, before);
    }
}
