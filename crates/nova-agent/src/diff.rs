// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! File changes as the window draws them: unified hunks of one file, made
//! from the old and new text of an edit (a line diff), from a unified diff
//! the agent gives, or from a whole file written or deleted. Bounded: the
//! hunks of one edit stop at [`DIFF_LIMIT`], the counts stay whole.

use serde::{Deserialize, Serialize};

/// The most hunk text one edit carries (all its files together).
pub const DIFF_LIMIT: usize = 64 * 1024;
/// Unchanged lines shown around a change.
const CONTEXT: usize = 3;
/// A line diff gives up past this many changes and shows the whole old
/// part removed and the new one added: its memory grows with their square.
const MAX_CHANGES: usize = 1000;

/// What happens to the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeKind {
    /// A new file.
    Add,
    Delete,
    /// Written whole: new, or over what was there (Claude's Write).
    Write,
    /// Parts of it change (a kind this build does not know reads as this).
    #[default]
    #[serde(other)]
    Update,
}

/// One file's change.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FileDiff {
    pub path: String,
    #[serde(default)]
    pub kind: ChangeKind,
    /// Unified hunks: `@@` headers and lines that start with ` `, `-` or `+`.
    #[serde(default)]
    pub hunks: String,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
    /// The hunks stop short of the change: more lines changed than shown.
    #[serde(default, skip_serializing_if = "is_false")]
    pub cut: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// A line of [`FileDiff::hunks`] as drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffLine<'a> {
    /// A hunk header: where the next lines are.
    Hunk(&'a str),
    Same(&'a str),
    Added(&'a str),
    Removed(&'a str),
}

impl FileDiff {
    /// The edits `(old, new)` of the file at `path`: each its own hunks,
    /// with `budget` bytes of hunk text at most.
    pub fn edits(path: &str, edits: &[(&str, &str)], budget: usize) -> FileDiff {
        let mut out = Out::new(budget);
        for (old, new) in edits {
            let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
            hunks(&ops(&a, &b), &mut out);
        }
        out.into_diff(path, ChangeKind::Update)
    }

    /// A file written or deleted whole: every line of `content` added (or
    /// removed, for [`ChangeKind::Delete`]).
    pub fn whole(path: &str, kind: ChangeKind, content: &str, budget: usize) -> FileDiff {
        let mut out = Out::new(budget);
        let n = content.lines().count();
        let (sign, header) = match kind {
            ChangeKind::Delete => ('-', format!("@@ -1,{n} +0,0 @@")),
            _ => ('+', format!("@@ -0,0 +1,{n} @@")),
        };
        if n > 0 {
            out.push('@', &header[1..]);
        }
        for line in content.lines() {
            out.push(sign, line);
        }
        out.into_diff(path, kind)
    }

    /// A unified diff as an agent gives it (headers before the first hunk
    /// are left out).
    pub fn unified(path: &str, kind: ChangeKind, text: &str, budget: usize) -> FileDiff {
        let mut out = Out::new(budget);
        let mut in_hunk = false;
        for line in text.lines() {
            if line.starts_with("@@") {
                in_hunk = true;
                out.push('@', &line[1..]);
            } else if line.starts_with("diff ") {
                in_hunk = false;
            } else if in_hunk {
                match line.chars().next() {
                    Some(c @ ('+' | '-' | ' ')) => out.push(c, &line[1..]),
                    // "\ No newline at end of file".
                    Some('\\') => {}
                    // An empty context line whose space was trimmed.
                    None => out.push(' ', ""),
                    Some(_) => in_hunk = false,
                }
            }
        }
        out.into_diff(path, kind)
    }

    /// The hunks line by line.
    pub fn lines(&self) -> impl Iterator<Item = DiffLine<'_>> {
        self.hunks.lines().map(|l| match l.as_bytes().first() {
            Some(b'@') => DiffLine::Hunk(l),
            Some(b'+') => DiffLine::Added(&l[1..]),
            Some(b'-') => DiffLine::Removed(&l[1..]),
            Some(b' ') => DiffLine::Same(&l[1..]),
            _ => DiffLine::Same(l),
        })
    }
}

/// Hunk text being written: counts every line, keeps lines while they fit.
struct Out {
    text: String,
    budget: usize,
    added: u32,
    removed: u32,
    cut: bool,
}

impl Out {
    fn new(budget: usize) -> Self {
        Self { text: String::new(), budget, added: 0, removed: 0, cut: false }
    }

    /// A line: `sign` is `+`, `-`, ` `, or `@` for a header.
    fn push(&mut self, sign: char, line: &str) {
        match sign {
            '+' => self.added += 1,
            '-' => self.removed += 1,
            _ => {}
        }
        if self.cut {
            return;
        }
        if self.text.len() + line.len() + 2 > self.budget {
            self.cut = true;
            return;
        }
        self.text.push(sign);
        self.text.push_str(line);
        self.text.push('\n');
    }

    fn into_diff(self, path: &str, kind: ChangeKind) -> FileDiff {
        FileDiff { path: path.into(), kind, hunks: self.text, added: self.added, removed: self.removed, cut: self.cut }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Same,
    Del,
    Ins,
}

/// The line operations that turn `a` into `b`, each with its line.
pub(crate) fn ops<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<(Op, &'a str)> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (ma, mb) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out: Vec<(Op, &str)> = a[..head].iter().map(|l| (Op::Same, *l)).collect();
    match myers(ma, mb) {
        Some(mid) => out.extend(mid),
        None => {
            out.extend(ma.iter().map(|l| (Op::Del, *l)));
            out.extend(mb.iter().map(|l| (Op::Ins, *l)));
        }
    }
    out.extend(a[a.len() - tail..].iter().map(|l| (Op::Same, *l)));
    out
}

/// Myers' shortest edit script; `None` past [`MAX_CHANGES`] changes.
fn myers<'a>(a: &[&'a str], b: &[&'a str]) -> Option<Vec<(Op, &'a str)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let max = (n + m) as usize;
    if max == 0 {
        return Some(Vec::new());
    }
    let off = max as isize;
    let mut v = vec![0isize; 2 * max + 2];
    // The furthest x on each diagonal k = -d..=d before round d.
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut end = None;
    'rounds: for d in 0..=max.min(MAX_CHANGES) as isize {
        trace.push(v[(off - d) as usize..=(off + d) as usize].to_vec());
        for k in (-d..=d).step_by(2) {
            let i = (off + k) as usize;
            let mut x = if k == -d || (k != d && v[i - 1] < v[i + 1]) { v[i + 1] } else { v[i - 1] + 1 };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            v[i] = x;
            if x >= n && y >= m {
                end = Some(d);
                break 'rounds;
            }
        }
    }
    let end = end?;
    let mut out = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..=end).rev() {
        let at = |k: isize| trace[d as usize][(k + d) as usize];
        let k = x - y;
        let prev_k = if k == -d || (k != d && at(k - 1) < at(k + 1)) { k + 1 } else { k - 1 };
        let prev_x = if d == 0 { 0 } else { at(prev_k) };
        let prev_y = prev_x - prev_k;
        while x > prev_x.max(0) && y > prev_y.max(0) {
            x -= 1;
            y -= 1;
            out.push((Op::Same, a[x as usize]));
        }
        if d > 0 {
            if x == prev_x {
                y -= 1;
                out.push((Op::Ins, b[y as usize]));
            } else {
                x -= 1;
                out.push((Op::Del, a[x as usize]));
            }
        }
    }
    out.reverse();
    Some(out)
}

/// The changes of `ops` as hunks with [`CONTEXT`] lines around them.
fn hunks(ops: &[(Op, &str)], out: &mut Out) {
    let changed: Vec<usize> = (0..ops.len()).filter(|&i| ops[i].0 != Op::Same).collect();
    let mut k = 0;
    while k < changed.len() {
        // Changes whose contexts would meet share a hunk.
        let first = changed[k];
        let mut last = first;
        while k + 1 < changed.len() && changed[k + 1] - last <= 2 * CONTEXT + 1 {
            k += 1;
            last = changed[k];
        }
        k += 1;
        let start = first.saturating_sub(CONTEXT);
        let end = (last + 1 + CONTEXT).min(ops.len());
        let before = &ops[..start];
        let old_at = before.iter().filter(|o| o.0 != Op::Ins).count() + 1;
        let new_at = before.iter().filter(|o| o.0 != Op::Del).count() + 1;
        let part = &ops[start..end];
        let old_n = part.iter().filter(|o| o.0 != Op::Ins).count();
        let new_n = part.iter().filter(|o| o.0 != Op::Del).count();
        out.push('@', &format!("@ -{old_at},{old_n} +{new_at},{new_n} @@"));
        for (op, line) in part {
            let sign = match op {
                Op::Same => ' ',
                Op::Del => '-',
                Op::Ins => '+',
            };
            out.push(sign, line);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edit_becomes_a_hunk_with_context() {
        let old = "fn main() {\n    let a = 1;\n    let b = 2;\n    println!(\"{a}\");\n}\n";
        let new = "fn main() {\n    let a = 1;\n    let b = 3;\n    let c = 4;\n    println!(\"{a}\");\n}\n";
        let d = FileDiff::edits("/p/main.rs", &[(old, new)], DIFF_LIMIT);
        assert_eq!((d.added, d.removed, d.cut, d.kind), (2, 1, false, ChangeKind::Update));
        assert_eq!(d.hunks, "@@ -1,5 +1,6 @@\n fn main() {\n     let a = 1;\n-    let b = 2;\n+    let b = 3;\n+    let c = 4;\n     println!(\"{a}\");\n }\n");
        let lines: Vec<DiffLine> = d.lines().collect();
        assert_eq!(lines[0], DiffLine::Hunk("@@ -1,5 +1,6 @@"));
        assert_eq!(lines[3], DiffLine::Removed("    let b = 2;"));
        assert_eq!(lines[4], DiffLine::Added("    let b = 3;"));
    }

    #[test]
    fn far_apart_changes_are_hunks_of_their_own_and_close_ones_share() {
        let old: Vec<String> = (1..=30).map(|i| format!("line {i}")).collect();
        let mut new = old.clone();
        new[1] = "changed 2".into();
        new[25] = "changed 26".into();
        let d = FileDiff::edits("f", &[(&old.join("\n"), &new.join("\n"))], DIFF_LIMIT);
        let headers: Vec<&str> = d.hunks.lines().filter(|l| l.starts_with("@@")).collect();
        assert_eq!(headers, ["@@ -1,5 +1,5 @@", "@@ -23,7 +23,7 @@"]);
        new[8] = "changed 9".into();
        let d = FileDiff::edits("f", &[(&old.join("\n"), &new.join("\n"))], DIFF_LIMIT);
        assert_eq!(d.hunks.lines().filter(|l| l.starts_with("@@")).count(), 2, "2 and 9 are 6 lines apart: one hunk");
        assert_eq!((d.added, d.removed), (3, 3));
    }

    #[test]
    fn multi_edits_and_pure_inserts_and_deletes() {
        let d = FileDiff::edits("f", &[("a", "a\nb"), ("x\ny", "")], DIFF_LIMIT);
        assert_eq!(d.hunks, "@@ -1,1 +1,2 @@\n a\n+b\n@@ -1,2 +1,0 @@\n-x\n-y\n");
        assert_eq!((d.added, d.removed), (1, 2));
        let same = FileDiff::edits("f", &[("a\nb", "a\nb")], DIFF_LIMIT);
        assert!(same.hunks.is_empty() && same.added == 0);
    }

    #[test]
    fn the_diff_is_the_shortest() {
        let a = ["a", "b", "c", "a", "b", "b", "a"];
        let b = ["c", "b", "a", "b", "a", "c"];
        let ops = ops(&a, &b);
        assert_eq!(ops.iter().filter(|o| o.0 != Op::Same).count(), 5, "Myers' example: D = 5");
        let back: Vec<&str> = ops.iter().filter(|o| o.0 != Op::Del).map(|o| o.1).collect();
        assert_eq!(back, b);
        let old: Vec<&str> = ops.iter().filter(|o| o.0 != Op::Ins).map(|o| o.1).collect();
        assert_eq!(old, a);
    }

    #[test]
    fn huge_changes_fall_back_and_hunks_stop_at_the_budget() {
        let old: String = (0..3000).map(|i| format!("old {i}\n")).collect();
        let new: String = (0..3000).map(|i| format!("new {i}\n")).collect();
        let d = FileDiff::edits("f", &[(&old, &new)], 4096);
        assert_eq!((d.added, d.removed), (3000, 3000), "counts stay whole");
        assert!(d.cut && d.hunks.len() <= 4096, "{}", d.hunks.len());
        assert!(d.hunks.ends_with('\n'), "whole lines only");
    }

    #[test]
    fn a_written_file_is_all_added_and_a_deleted_one_all_removed() {
        let d = FileDiff::whole("/p/new.txt", ChangeKind::Write, "one\ntwo\n", DIFF_LIMIT);
        assert_eq!((d.hunks.as_str(), d.added, d.removed), ("@@ -0,0 +1,2 @@\n+one\n+two\n", 2, 0));
        let d = FileDiff::whole("/p/old.txt", ChangeKind::Delete, "x\n", DIFF_LIMIT);
        assert_eq!((d.hunks.as_str(), d.removed), ("@@ -1,1 +0,0 @@\n-x\n", 1));
        assert!(FileDiff::whole("e", ChangeKind::Add, "", DIFF_LIMIT).hunks.is_empty());
    }

    #[test]
    fn a_unified_diff_keeps_its_hunks_and_drops_headers() {
        // As Codex 0.164 sends an update (recorded), and as git writes one.
        let d = FileDiff::unified("a.txt", ChangeKind::Update, "@@ -1 +1,2 @@\n-hi\n+hello\n+world\n", DIFF_LIMIT);
        assert_eq!((d.hunks.as_str(), d.added, d.removed), ("@@ -1 +1,2 @@\n-hi\n+hello\n+world\n", 2, 1));
        let git = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@\n a\n-b\n+c\n\n\\ No newline at end of file\n";
        let d = FileDiff::unified("x", ChangeKind::Update, git, DIFF_LIMIT);
        assert_eq!((d.hunks.as_str(), d.added, d.removed), ("@@ -1,3 +1,3 @@\n a\n-b\n+c\n \n", 1, 1));
    }

    #[test]
    fn old_and_new_kinds_read() {
        let d: FileDiff = serde_json::from_str(r#"{"path":"a","kind":"rename","hunks":"+x\n","added":1}"#).unwrap();
        assert_eq!((d.kind, d.removed, d.cut), (ChangeKind::Update, 0, false), "an unknown kind and missing fields");
        assert!(!serde_json::to_string(&d).unwrap().contains("cut"));
    }
}
