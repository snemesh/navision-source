// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A file's hunks as the pane's rows: each line with its number in the
//! file (the new one, the old one for a removed line) and the unchanged
//! stretch between two hunks folded into one row that says how long it is,
//! as GitHub and Claude Code fold theirs.

use crate::words::forge as w;
use super::super::super::diff::Kind;
use nova_brain::{DiffLine, FileDiff};

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    pub kind: Kind,
    /// Its line in the file; `None` for a folded stretch or a note.
    pub number: Option<u32>,
    pub text: String,
}

/// The rows of `file`. `numbered`: the hunk headers count lines of the
/// file itself (git's do; an agent's edit counts lines of the part it
/// replaced, and its hunks get no numbers).
pub(super) fn rows(file: &FileDiff, numbered: bool) -> Vec<Row> {
    let mut out = Vec::new();
    // Where the previous hunk ended in the old file.
    let mut old_end: Option<u32> = None;
    let (mut old, mut new) = (0u32, 0u32);
    for line in file.lines() {
        match line {
            DiffLine::Hunk(h) => {
                let at = header(h).filter(|_| numbered);
                let gap = match (at, old_end) {
                    (Some(((o, _), _)), Some(end)) => (o > end).then(|| o - end),
                    (Some(((o, _), _)), None) => (o > 1).then(|| o - 1),
                    // No numbers: a plain ⋯ between hunks.
                    (None, Some(_)) => Some(0),
                    (None, None) => None,
                };
                if let Some(n) = gap {
                    let text = if n == 0 { "⋯".to_string() } else { w::unchanged(&w::LINES.count(n as usize)) };
                    out.push(Row { kind: Kind::Gap, number: None, text });
                }
                if let Some(((o, ol), (n, _))) = at {
                    old = o;
                    new = n;
                    old_end = Some(o + ol);
                } else {
                    old_end = Some(0);
                }
            }
            DiffLine::Same(t) => {
                out.push(row(Kind::Same, numbered.then_some(new), t));
                old += 1;
                new += 1;
            }
            DiffLine::Added(t) => {
                out.push(row(Kind::Added, numbered.then_some(new), t));
                new += 1;
            }
            DiffLine::Removed(t) => {
                out.push(row(Kind::Removed, numbered.then_some(old), t));
                old += 1;
            }
        }
    }
    if file.cut {
        out.push(Row { kind: Kind::Gap, number: None, text: w::cut_change().into() });
    }
    out
}

fn row(kind: Kind, number: Option<u32>, text: &str) -> Row {
    // The font has no tab stops.
    Row { kind, number, text: text.replace('\t', "    ") }
}

/// `@@ -o,ol +n,nl @@ …` as `((o, ol), (n, nl))`; a missing length is 1.
fn header(h: &str) -> Option<((u32, u32), (u32, u32))> {
    let mut parts = h.split_whitespace().skip(1);
    let range = |s: &str, sign: char| -> Option<(u32, u32)> {
        let s = s.strip_prefix(sign)?;
        let (at, len) = s.split_once(',').unwrap_or((s, "1"));
        Some((at.parse().ok()?, len.parse().ok()?))
    };
    Some((range(parts.next()?, '-')?, range(parts.next()?, '+')?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_brain::ChangeKind;

    fn git(hunks: &str) -> FileDiff {
        FileDiff::unified("a.rs", ChangeKind::Update, hunks, 64 * 1024)
    }

    #[test]
    fn lines_carry_their_numbers_and_gaps_say_how_long_they_are() {
        let f = git("@@ -41,3 +41,4 @@ fn side_list\n let now = 1;\n-let a = 2;\n+let a = 3;\n+// note\n }\n@@ -60,2 +61,2 @@\n x\n-y\n+z\n");
        let r = rows(&f, true);
        assert_eq!(r[0], Row { kind: Kind::Gap, number: None, text: "⋯ 40 строк без изменений".into() }, "the file's start");
        let numbers: Vec<(Kind, Option<u32>)> = r[1..6].iter().map(|r| (r.kind, r.number)).collect();
        assert_eq!(numbers, [(Kind::Same, Some(41)), (Kind::Removed, Some(42)), (Kind::Added, Some(42)), (Kind::Added, Some(43)), (Kind::Same, Some(44))]);
        assert_eq!(r[6].text, "⋯ 16 строк без изменений", "44..60 in the old file");
        assert_eq!((r[7].number, r[8].number, r[9].number), (Some(61), Some(61), Some(62)));
    }

    #[test]
    fn edits_of_an_agent_get_no_numbers_and_a_cut_change_says_so() {
        let mut f = FileDiff::edits("a.rs", &[("a\nb", "a\nc"), ("x", "y")], 64 * 1024);
        f.cut = true;
        let r = rows(&f, false);
        assert!(r.iter().all(|r| r.number.is_none()));
        assert_eq!(r.iter().filter(|r| r.text == "⋯").count(), 1, "between the two edits, no length to say");
        assert!(r.last().unwrap().text.starts_with("… изменение длиннее"));
        let new = FileDiff::whole("n", ChangeKind::Add, "one\n\ttwo\n", 1024);
        let r = rows(&new, true);
        assert_eq!((r.len(), r[1].number, r[1].text.as_str()), (2, Some(2), "    two"), "a new file from line 1, no gap");
    }

    #[test]
    fn headers_read() {
        assert_eq!(header("@@ -1 +1,2 @@"), Some(((1, 1), (1, 2))));
        assert_eq!(header("@@ -0,0 +1,3 @@ fn x"), Some(((0, 0), (1, 3))));
        assert_eq!(header("@@ nonsense"), None);
    }
}
