// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! An answer caught mid-stream, made to read sensibly: emphasis or inline
//! code opened on the last line and not closed yet is closed for now, so
//! `**Doc` shows as bold «Doc» rather than two stars. An unclosed fence
//! needs nothing: the parser takes it as code to the end.

use std::borrow::Cow;

/// `text` with the marks opened on its last line closed, unless that line
/// is inside an open fence.
pub fn close_tail(text: &str) -> Cow<'_, str> {
    if in_open_fence(text) {
        return Cow::Borrowed(text);
    }
    let last = text.rsplit('\n').next().unwrap_or(text);
    // A fence being typed, a rule or a list mark alone: nothing to close.
    let t = last.trim_start();
    if t.starts_with("```") || t.starts_with("~~~") || t.starts_with('|') {
        return Cow::Borrowed(text);
    }
    let mut add = String::new();
    // A backtick left open opens code only when text follows it: one
    // before a blank is a backtick written in words («клавишей ` в игре»).
    let parts: Vec<&str> = last.split('`').collect();
    let open_code = parts.len().is_multiple_of(2) && opens(parts[parts.len() - 1]);
    // Marks inside inline code are letters: count outside it. The parts
    // are kept apart by a letter, so a mark before code is not taken for
    // one before a blank, and one at the end may still be followed by text.
    let mut outside = String::new();
    for (n, part) in parts.iter().enumerate() {
        if n.is_multiple_of(2) || n == parts.len() - 1 && !open_code {
            outside.push_str(part);
            outside.push('x');
        }
    }
    if open_code {
        add.push('`');
    }
    // Only a mark that can open emphasis (text right after it) is closed:
    // `2 ** 10` is Python's power, not bold to come.
    for mark in ["**", "~~"] {
        if outside.matches(mark).count() % 2 == 1 && outside.rfind(mark).is_some_and(|i| opens(&outside[i + mark.len()..])) {
            add.push_str(mark);
        }
    }
    if add.is_empty() || last.trim_end().ends_with(['*', '~']) && last.trim().chars().all(|c| matches!(c, '*' | '~' | ' ' | '-')) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(format!("{text}{add}"))
}

/// Does a mark followed by `rest` open something: text, not a blank, comes right after it.
fn opens(rest: &str) -> bool {
    rest.chars().next().is_none_or(|c| !c.is_whitespace())
}

/// Is the end of `text` inside a fenced code block that has not closed?
/// A fence in a quote or a list item (`> ```py`, `- ```py`) counts: its
/// container's marks are skipped. The closing fence is on a line of the
/// same quotes and no list mark, indented at most 3 columns past where
/// its container's text starts, as CommonMark has it.
fn in_open_fence(text: &str) -> bool {
    // The fence's character and length, its container's column and quotes.
    let mut open: Option<(char, usize, usize, usize)> = None;
    for line in text.lines() {
        let m = past_marks(line);
        let t = m.text;
        let Some(c) = t.chars().next().filter(|c| *c == '`' || *c == '~') else { continue };
        let n = t.chars().take_while(|x| *x == c).count();
        if n < 3 {
            continue;
        }
        match open {
            None if m.indent <= 3 => open = Some((c, n, m.col - m.indent, m.quotes)),
            Some((oc, on, base, quotes)) if oc == c && n >= on && t[n..].trim().is_empty() && m.quotes == quotes && !m.listed && m.col <= base + 3 => {
                open = None;
            }
            _ => {}
        }
    }
    open.is_some()
}

/// A line past the marks of the quotes and list items it opens with.
struct Marked<'a> {
    /// The column its text starts at, and the blanks right before it.
    col: usize,
    indent: usize,
    /// Quote marks (`>`) passed, and whether a list item's mark was.
    quotes: usize,
    listed: bool,
    text: &'a str,
}

fn past_marks(line: &str) -> Marked<'_> {
    let (mut rest, mut quotes, mut listed) = (line, 0, false);
    loop {
        let t = rest.trim_start_matches(' ');
        let digits = t.bytes().take_while(u8::is_ascii_digit).count();
        let mark = match t.as_bytes() {
            [b'>', ..] => {
                quotes += 1;
                1
            }
            [b'-' | b'*' | b'+', b' ', ..] => 2,
            _ if (1..10).contains(&digits) && matches!(t.as_bytes().get(digits..digits + 2), Some([b'.' | b')', b' '])) => digits + 2,
            _ => return Marked { col: line.len() - t.len(), indent: rest.len() - t.len(), quotes, listed, text: t },
        };
        listed |= t.as_bytes()[0] != b'>';
        rest = &t[mark..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_opened_on_the_last_line_close_for_now() {
        assert_eq!(close_tail("Готово: **важн"), "Готово: **важн**");
        assert_eq!(close_tail("запусти `cargo te"), "запусти `cargo te`");
        assert_eq!(close_tail("было ~~так"), "было ~~так~~");
        assert_eq!(close_tail("**a** и `b`"), "**a** и `b`", "closed marks stay as they are");
        assert_eq!(close_tail("код `a**b` и **c"), "код `a**b` и **c**", "stars inside code do not count");
        assert_eq!(close_tail("**жирный\nновая строка"), "**жирный\nновая строка", "only the last line");
    }

    #[test]
    fn inside_an_open_fence_nothing_changes() {
        let text = "Вот:\n```rust\nlet a = **b;\n";
        assert_eq!(close_tail(text), text);
        let closed = "```\nx\n```\nи **так";
        assert_eq!(close_tail(closed), "```\nx\n```\nи **так**");
        assert_eq!(close_tail("````\n```\nstill code **"), "````\n```\nstill code **", "a shorter fence does not close a longer one");
        assert_eq!(close_tail("```md\n- ```\n> ```\nstill code **"), "```md\n- ```\n> ```\nstill code **", "marks before a fence in code are code");
        assert_eq!(close_tail("```\n      ```\nstill code **"), "```\n      ```\nstill code **", "a fence indented past 3 is code");
        assert_eq!(close_tail("> ```\n> x\n> ```\n> и **так"), "> ```\n> x\n> ```\n> и **так**", "a fence in a quote closes too");
    }

    /// A whole answer may end with marks that open nothing: `**` or a
    /// backtick before a blank is shown as written, not closed.
    #[test]
    fn marks_before_a_blank_are_not_closed() {
        assert_eq!(close_tail("Степень в Python: 2 ** 10"), "Степень в Python: 2 ** 10");
        assert_eq!(close_tail("Консоль открывается клавишей ` в игре"), "Консоль открывается клавишей ` в игре");
        assert_eq!(close_tail("a ~~ b"), "a ~~ b");
        assert_eq!(close_tail("клавиша ` и **жирн"), "клавиша ` и **жирн**", "marks after a literal backtick still count");
        assert_eq!(close_tail("**`code`"), "**`code`**", "code right after the mark is text after it");
        let doc = crate::parse("Консоль открывается клавишей ` в игре");
        let Some(crate::Block::Para(i)) = doc.blocks.last() else { panic!("{doc:?}") };
        assert!(i.spans.iter().all(|s| !s.style.code), "{:?}", i.spans);
    }

    #[test]
    fn rules_and_lone_marks_stay() {
        assert_eq!(close_tail("***"), "***");
        assert_eq!(close_tail("* **"), "* **");
    }
}
