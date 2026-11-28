// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Edits an editor of code makes beyond a text field's: Enter keeps the
//! line's indent (one step more after an opening bracket), Tab indents —
//! the selected lines when the selection spans lines — and Shift+Tab
//! takes one step of indent off. Brackets and quotes come in pairs
//! (`pairs`); whole lines move, double, go and are commented out
//! (`lines`). Each is one step of undo.

pub mod lines;
pub mod pairs;

use nova_text::Buffer;
use std::ops::Range;

/// A new line at the caret with the current line's indent, one `unit`
/// more after `{`, `[`, `(` (and `:` where `colon` says it opens a block);
/// between a bracket and its pair, the closing one goes to a line of its
/// own below.
pub fn newline(buf: &mut Buffer, unit: &str, colon: bool) {
    let at = buf.selection().map_or(buf.caret(), |s| s.start);
    let start = buf.line_start(buf.line_of(at));
    let line = buf.slice(start..at).into_owned();
    let lead = &line[..line.len() - line.trim_start_matches([' ', '\t']).len()];
    let opens = match line.trim_end().chars().next_back() {
        Some('{' | '[' | '(') => true,
        Some(':') => colon,
        _ => false,
    };
    let mut s = format!("\n{lead}");
    if opens {
        s.push_str(unit);
    }
    let end = buf.selection().map_or(at, |s| s.end);
    let next = buf.rope().get_char(buf.rope().byte_to_char(end.min(buf.len())));
    let open = line.trim_end().chars().next_back();
    let closes = matches!((open, next), (Some('{'), Some('}')) | (Some('['), Some(']')) | (Some('('), Some(')')));
    if closes && end == at {
        let caret = at + s.len();
        buf.edit_many(vec![(at..at, format!("{s}\n{lead}"))], caret..caret);
        return;
    }
    buf.paste(&s);
}

/// The lines a selection covers (a selection ending at a line's start
/// leaves that line out), as the range from the first's start to the
/// last's end.
pub(crate) fn lines_of(buf: &Buffer, sel: Range<usize>) -> Range<usize> {
    let first = buf.line_of(sel.start);
    let mut last = buf.line_of(sel.end);
    if sel.end > sel.start && last > first && buf.line_start(last) == sel.end {
        last -= 1;
    }
    buf.line_start(first)..buf.line_range(last).end
}

/// Tab: the unit at the caret, or every covered line indented when the
/// selection spans lines (they stay selected).
pub fn indent(buf: &mut Buffer, unit: &str) {
    let sel = match buf.selection() {
        Some(s) if buf.line_of(s.start) != buf.line_of(s.end) => s,
        _ => return buf.type_text(unit),
    };
    let block = lines_of(buf, sel);
    let text = buf.slice(block.clone()).into_owned();
    let new: Vec<String> = text.split('\n').map(|l| if l.trim().is_empty() { l.to_string() } else { format!("{unit}{l}") }).collect();
    replace_lines(buf, block, &new.join("\n"));
}

/// Shift+Tab: one step of indent (a tab, or up to `width` spaces) off
/// every line the caret or the selection covers.
pub fn outdent(buf: &mut Buffer, width: usize) {
    let sel = buf.selection().unwrap_or(buf.caret()..buf.caret());
    let caret = buf.caret();
    let block = lines_of(buf, sel);
    let text = buf.slice(block.clone()).into_owned();
    let mut removed_first = 0;
    let new: Vec<String> = text
        .split('\n')
        .enumerate()
        .map(|(k, l)| {
            let n = if l.starts_with('\t') { 1 } else { l.len() - l.trim_start_matches(' ').len() }.min(width.max(1));
            if k == 0 {
                removed_first = n;
            }
            l[n..].to_string()
        })
        .collect();
    let new = new.join("\n");
    if new.len() == block.len() {
        return;
    }
    if buf.selection().is_some() {
        replace_lines(buf, block, &new);
    } else {
        let at = caret.saturating_sub(removed_first).max(block.start);
        buf.edit_many(vec![(block, new)], at..at);
    }
}

/// `block` replaced by `new`, which stays selected.
fn replace_lines(buf: &mut Buffer, block: Range<usize>, new: &str) {
    let sel = block.start..block.start + new.len();
    buf.edit_many(vec![(block, new.to_string())], sel);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str, caret: usize) -> Buffer {
        let mut b = Buffer::new(text);
        b.place(caret, false);
        b
    }

    #[test]
    fn enter_keeps_the_indent_and_opens_blocks() {
        let mut b = at("    let x = {", 13);
        newline(&mut b, "    ", false);
        assert_eq!(b.text(), "    let x = {\n        ");
        let mut b = at("\tif a:", 6);
        newline(&mut b, "\t", true);
        assert_eq!(b.text(), "\tif a:\n\t\t");
        let mut b = at("f() {}", 5);
        newline(&mut b, "    ", false);
        b.type_text("x");
        assert_eq!(b.text(), "f() {\n    x\n}", "the closing bracket on its own line");
        let mut b = at("  key: x", 8);
        newline(&mut b, "  ", true);
        assert_eq!(b.text(), "  key: x\n  ");
        b.undo();
        assert_eq!(b.text(), "  key: x", "one step of undo");
    }

    #[test]
    fn tab_indents_the_selected_lines() {
        let mut b = at("ab", 1);
        indent(&mut b, "  ");
        assert_eq!(b.text(), "a  b", "no selection: at the caret");
        let mut b = Buffer::new("one\n\ntwo\nthree");
        b.select(1..6);
        indent(&mut b, "\t");
        assert_eq!(b.text(), "\tone\n\n\ttwo\nthree", "blank lines stay blank, «three» is not covered");
        assert_eq!(b.selected().as_deref(), Some("\tone\n\n\ttwo"));
        b.undo();
        assert_eq!(b.text(), "one\n\ntwo\nthree");
    }

    #[test]
    fn shift_tab_takes_a_step_off() {
        let mut b = at("        x\n  y", 9);
        outdent(&mut b, 4);
        assert_eq!((b.text(), b.caret()), ("    x\n  y".to_string(), 5));
        let mut b = Buffer::new("    a\n\tb\n  c\nd");
        b.select_all();
        outdent(&mut b, 4);
        assert_eq!(b.text(), "a\nb\nc\nd");
        let mut b = at("x", 1);
        outdent(&mut b, 4);
        assert_eq!((b.text(), b.caret()), ("x".to_string(), 1), "nothing to take off");
        let b = Buffer::new("a\nb\nc");
        assert_eq!(lines_of(&b, 2..4), 2..3, "a selection ending at a line's start leaves it out");
    }
}
