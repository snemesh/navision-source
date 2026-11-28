// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Whole lines, as code editors work with them: ⌘/ comments the lines
//! out (or back in) with the language's comment, ⌥↑ ⌥↓ move them, ⇧⌥↓
//! doubles them, ⇧⌘K takes them out, ⌘↩ and ⇧⌘↩ open a line below or
//! above. The lines are those the caret or the selection covers; the
//! selection moves with them. Each is one step of undo.

use super::lines_of;
use nova_syntax::Lang;
use nova_text::Buffer;

/// ⌘/: the lines out with `lang`'s line comment, or back in when all of
/// them are out; a language with block comments only wraps them.
pub fn toggle_comment(buf: &mut Buffer, lang: Option<Lang>) {
    let sel = buf.selection().unwrap_or(buf.caret()..buf.caret());
    let block = lines_of(buf, sel.clone());
    let text = buf.slice(block.clone()).into_owned();
    let (caret, anchor) = (buf.caret(), buf.anchor());
    if let Some(token) = lang.and_then(Lang::line_comment).or(if lang.and_then(Lang::block_comment).is_none() { Some("#") } else { None }) {
        let lines: Vec<&str> = text.split('\n').collect();
        let code: Vec<&&str> = lines.iter().filter(|l| !l.trim().is_empty()).collect();
        let all_out = !code.is_empty() && code.iter().all(|l| l.trim_start().starts_with(token));
        // The common indent in characters, not bytes: lines indented with
        // different whitespace (a tab, a pasted no-break space) share no
        // byte width, and each line cuts at its own char boundary.
        let indent = code.iter().map(|l| l.chars().take_while(|c| c.is_whitespace()).count()).min().unwrap_or(0);
        // Per line: where it starts in the old text, the column of the
        // change and how much the line grew there.
        let mut changes = Vec::new();
        let mut new = Vec::new();
        let mut start = block.start;
        for l in &lines {
            let (line, col, grew) = if l.trim().is_empty() {
                (l.to_string(), 0, 0isize)
            } else if all_out {
                let lead = l.len() - l.trim_start().len();
                let rest = &l[lead + token.len()..];
                let rest = rest.strip_prefix(' ').unwrap_or(rest);
                (format!("{}{rest}", &l[..lead]), lead, rest.len() as isize - (l.len() - lead) as isize)
            } else {
                let at = l.char_indices().nth(indent).map_or(l.len(), |(i, _)| i);
                (format!("{}{token} {}", &l[..at], &l[at..]), at, token.len() as isize + 1)
            };
            changes.push((start, col, grew));
            new.push(line);
            start += l.len() + 1;
        }
        // A place keeps its letter: it moves by what the lines before it
        // and its own line (left of it) grew.
        let map = |p: usize| {
            let mut by = 0isize;
            for &(s, col, grew) in &changes {
                if p < s {
                    break;
                }
                let in_line = p - s;
                by += if in_line >= col { grew } else { 0 };
                if in_line >= col && grew < 0 && in_line < col + grew.unsigned_abs() {
                    by += (col + grew.unsigned_abs() - in_line) as isize;
                }
            }
            (p as isize + by).max(block.start as isize) as usize
        };
        let (a, c) = (map(anchor), map(caret));
        buf.edit_many(vec![(block, new.join("\n"))], a..c);
        return;
    }
    let Some((open, close)) = lang.and_then(Lang::block_comment) else { return };
    let trimmed = text.trim();
    let new = match trimmed.strip_prefix(open).and_then(|t| t.strip_suffix(close)) {
        Some(inner) => {
            let lead = &text[..text.len() - text.trim_start().len()];
            format!("{lead}{}", inner.trim())
        }
        None => {
            let lead = &text[..text.len() - text.trim_start().len()];
            format!("{lead}{open} {} {close}", text.trim_start())
        }
    };
    let end = block.start + new.len();
    buf.edit_many(vec![(block.clone(), new)], block.start..end);
}

/// ⌥↑ (`up`) or ⌥↓: the lines covered swap with the line above or below.
pub fn move_lines(buf: &mut Buffer, up: bool) {
    let sel = buf.selection().unwrap_or(buf.caret()..buf.caret());
    let block = lines_of(buf, sel);
    let (first, last) = (buf.line_of(block.start), buf.line_of(block.end));
    let (caret, anchor) = (buf.caret(), buf.anchor());
    let lines = buf.slice(block.clone()).into_owned();
    if up {
        if first == 0 {
            return;
        }
        let other = buf.line_range(first - 1);
        let above = buf.slice(other.clone()).into_owned();
        let by = above.len() + 1;
        buf.edit_many(vec![(other.start..block.end, format!("{lines}\n{above}"))], (anchor - by)..(caret - by));
        reorder(buf, anchor - by, caret - by);
    } else {
        if last + 1 >= buf.lines() {
            return;
        }
        let other = buf.line_range(last + 1);
        let below = buf.slice(other.clone()).into_owned();
        let by = below.len() + 1;
        buf.edit_many(vec![(block.start..other.end, format!("{below}\n{lines}"))], (anchor + by)..(caret + by));
        reorder(buf, anchor + by, caret + by);
    }
}

/// The selection back with its anchor and caret where they were.
fn reorder(buf: &mut Buffer, anchor: usize, caret: usize) {
    buf.select(anchor..anchor);
    buf.place(caret, true);
}

/// ⇧⌥↓: the lines covered once more below them; the selection goes with
/// the copy.
pub fn duplicate_lines(buf: &mut Buffer) {
    let sel = buf.selection().unwrap_or(buf.caret()..buf.caret());
    let block = lines_of(buf, sel);
    let (caret, anchor) = (buf.caret(), buf.anchor());
    let lines = buf.slice(block.clone()).into_owned();
    let by = lines.len() + 1;
    buf.edit_many(vec![(block.end..block.end, format!("\n{lines}"))], 0..0);
    reorder(buf, anchor + by, caret + by);
}

/// ⇧⌘K: the lines covered go, with their line break.
pub fn delete_lines(buf: &mut Buffer) {
    let sel = buf.selection().unwrap_or(buf.caret()..buf.caret());
    let block = lines_of(buf, sel);
    let (start, end) = if block.end < buf.len() { (block.start, block.end + 1) } else { (block.start.saturating_sub(usize::from(block.start > 0)), block.end) };
    let at = start.min(buf.len());
    buf.edit_many(vec![(start..end, String::new())], at..at);
    let line = buf.line_of(at);
    let to = buf.line_start(line).max(if start < block.start { buf.line_start(line) } else { at });
    buf.place(to, false);
}

/// ⌘↩ (`above` false) or ⇧⌘↩: a new line below or above the caret's, with
/// its indent; the caret on it.
pub fn open_line(buf: &mut Buffer, above: bool) {
    let line = buf.line_of(buf.caret());
    let range = buf.line_range(line);
    let text = buf.slice(range.clone()).into_owned();
    let lead = &text[..text.len() - text.trim_start_matches([' ', '\t']).len()];
    if above {
        let at = range.start + lead.len();
        buf.edit_many(vec![(range.start..range.start, format!("{lead}\n"))], at..at);
    } else {
        let at = range.end + 1 + lead.len();
        buf.edit_many(vec![(range.end..range.end, format!("\n{lead}"))], at..at);
    }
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
    fn comments_go_on_at_the_lines_indent_and_come_off() {
        let mut b = Buffer::new("fn a() {\n    x();\n\n    y();\n}");
        b.select(9..25);
        toggle_comment(&mut b, Some(Lang::Rust));
        assert_eq!(b.text(), "fn a() {\n    // x();\n\n    // y();\n}");
        toggle_comment(&mut b, Some(Lang::Rust));
        assert_eq!(b.text(), "fn a() {\n    x();\n\n    y();\n}", "and off again");
        let mut b = at("key: 1", 2);
        toggle_comment(&mut b, Some(Lang::Yaml));
        assert_eq!((b.text(), b.caret()), ("# key: 1".to_string(), 4), "the caret stays on its letter");
        let mut b = at("<p>hi</p>", 0);
        toggle_comment(&mut b, Some(Lang::Html));
        assert_eq!(b.text(), "<!-- <p>hi</p> -->");
        toggle_comment(&mut b, Some(Lang::Html));
        assert_eq!(b.text(), "<p>hi</p>");
    }

    /// Lines indented with different whitespace — a space, a no-break
    /// space, a tab, an ideographic space — share no byte width of indent:
    /// the comment goes in at the common indent counted in letters, and no
    /// line is cut inside a multi-byte character.
    #[test]
    fn comments_go_on_over_lines_indented_with_different_whitespace() {
        let mut b = Buffer::new(" a\n\u{a0}b\n\tc\n\u{3000}\u{3000}d");
        b.select(0..b.len());
        toggle_comment(&mut b, Some(Lang::Rust));
        assert_eq!(b.text(), " // a\n\u{a0}// b\n\t// c\n\u{3000}// \u{3000}d");
        toggle_comment(&mut b, Some(Lang::Rust));
        assert_eq!(b.text(), " a\n\u{a0}b\n\tc\n\u{3000}\u{3000}d", "and off again");
    }

    #[test]
    fn lines_move_double_and_go() {
        let mut b = at("a\nb\nc", 2);
        move_lines(&mut b, true);
        assert_eq!((b.text(), b.caret()), ("b\na\nc".to_string(), 0));
        move_lines(&mut b, false);
        move_lines(&mut b, false);
        assert_eq!((b.text(), b.caret()), ("a\nc\nb".to_string(), 4));
        move_lines(&mut b, false);
        assert_eq!(b.text(), "a\nc\nb", "the last line goes no further");
        let mut b = at("one\ntwo", 1);
        duplicate_lines(&mut b);
        assert_eq!((b.text(), b.caret()), ("one\none\ntwo".to_string(), 5));
        delete_lines(&mut b);
        assert_eq!(b.text(), "one\ntwo");
        let mut b = at("one\ntwo", 5);
        delete_lines(&mut b);
        assert_eq!(b.text(), "one", "the last line takes the break before it");
        b.undo();
        assert_eq!(b.text(), "one\ntwo");
    }

    #[test]
    fn new_lines_below_and_above_keep_the_indent() {
        let mut b = at("    let a = 1;", 6);
        open_line(&mut b, false);
        b.type_text("x");
        assert_eq!(b.text(), "    let a = 1;\n    x");
        let mut b = at("  b", 3);
        open_line(&mut b, true);
        assert_eq!((b.text(), b.caret()), ("  \n  b".to_string(), 2));
    }
}
