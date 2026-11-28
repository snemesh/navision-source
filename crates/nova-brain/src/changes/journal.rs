// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The journal's adapter: what the session's own edit calls changed, file
//! by file — the calls' diffs summed by path, as the agents give them
//! (Claude's Edit, MultiEdit and Write; Codex's file changes). It knows
//! nothing of shell commands; [`super::git`] does, where there is a
//! repository.
//!
//! A file's later calls go on from its earlier ones: edits add their hunks
//! and their counts, a write or a deletion replaces what came before, a
//! file created and deleted in the session is no change at all.

use super::{relative, Ask, ChangesSource, Origin, Place, SessionChanges, Unavailable};
use crate::{ChangeKind, Entry, Event, FileDiff, Item, Tool};
use nova_agent::DIFF_LIMIT;
use std::collections::{BTreeMap, HashSet};

/// The journal as a source: it always answers, with nothing if the
/// session edited nothing.
pub struct Journal;

impl ChangesSource for Journal {
    fn read(&self, ask: &Ask) -> Result<SessionChanges, Unavailable> {
        let edits = ask.edits.iter().map(|f| FileDiff { path: relative(&f.path, &ask.cwd), ..f.clone() });
        Ok(SessionChanges { place: Place::Folder(ask.cwd.clone()), files: merge(edits), hunks_of: None, from: Origin::Journal })
    }
}

/// The files each edit call of `entries` changed, in order; calls that
/// failed (or were denied) changed nothing and are left out.
pub fn edits(entries: &[Entry]) -> Vec<FileDiff> {
    let failed: HashSet<&str> = entries
        .iter()
        .filter_map(|e| match &e.item {
            Item::Agent { event: Event::ToolFinished { id, ok: false, .. } } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    for e in entries {
        let Item::Agent { event: Event::ToolStarted { id, tool: Tool::Edit { path, diff, files } } } = &e.item else { continue };
        if failed.contains(id.as_str()) {
            continue;
        }
        match (files.is_empty(), diff) {
            (false, _) => out.extend(files.iter().cloned()),
            // An older journal's raw diff (Codex).
            (true, Some(diff)) => out.push(FileDiff::unified(path, ChangeKind::Update, diff, DIFF_LIMIT)),
            (true, None) => {}
        }
    }
    out
}

/// `edits` (in the order they were made) summed per path, by path.
pub fn merge(edits: impl IntoIterator<Item = FileDiff>) -> Vec<FileDiff> {
    let mut files: BTreeMap<String, FileDiff> = BTreeMap::new();
    for d in edits {
        let Some(e) = files.get_mut(&d.path) else {
            files.insert(d.path.clone(), d);
            continue;
        };
        match d.kind {
            // Created here and gone again: nothing changed.
            ChangeKind::Delete if e.kind == ChangeKind::Add => {
                files.remove(&d.path);
            }
            ChangeKind::Delete => *e = d,
            // Written whole: what came before is gone; a file created here
            // stays new.
            ChangeKind::Write | ChangeKind::Add => {
                let kind = match (e.kind, d.kind) {
                    (ChangeKind::Add, _) => ChangeKind::Add,
                    (ChangeKind::Delete, _) => ChangeKind::Write,
                    (_, kind) => kind,
                };
                *e = FileDiff { kind, ..d };
            }
            ChangeKind::Update => {
                e.added += d.added;
                e.removed += d.removed;
                // One file shows as much as one edit may ([`DIFF_LIMIT`]: the
                // most hunk text the window draws of a change).
                if e.cut || d.cut || e.hunks.len() + d.hunks.len() > DIFF_LIMIT {
                    e.cut = true;
                } else {
                    e.hunks.push_str(&d.hunks);
                }
                if e.kind == ChangeKind::Delete {
                    e.kind = ChangeKind::Write;
                }
            }
        }
    }
    files.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Entry;

    fn started(seq: u64, id: &str, files: Vec<FileDiff>) -> Entry {
        let path = files.iter().map(|f| f.path.clone()).collect::<Vec<_>>().join(", ");
        Entry { seq, at: 0, item: Item::Agent { event: Event::ToolStarted { id: id.into(), tool: Tool::Edit { path, diff: None, files } } } }
    }
    fn finished(seq: u64, id: &str, ok: bool) -> Entry {
        Entry { seq, at: 0, item: Item::Agent { event: Event::ToolFinished { id: id.into(), ok, output: String::new() } } }
    }
    /// Claude's Edit, as its adapter makes it.
    fn claude_edit(path: &str, old: &str, new: &str) -> FileDiff {
        FileDiff::edits(path, &[(old, new)], DIFF_LIMIT)
    }

    #[test]
    fn edits_of_one_file_add_up() {
        let files = merge([claude_edit("/p/a.rs", "a\nb", "a\nc"), claude_edit("/p/b.rs", "x", "y\nz"), claude_edit("/p/a.rs", "q", "")]);
        assert_eq!(files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["/p/a.rs", "/p/b.rs"], "by path");
        let a = &files[0];
        assert_eq!((a.added, a.removed, a.kind), (1, 2, ChangeKind::Update));
        assert_eq!(a.hunks.lines().filter(|l| l.starts_with("@@")).count(), 2, "each edit's hunk, in order");
        assert!(a.hunks.ends_with("-q\n"));
    }

    #[test]
    fn a_write_replaces_and_a_created_then_deleted_file_is_no_change() {
        let write = |p: &str, text: &str| FileDiff::whole(p, ChangeKind::Write, text, DIFF_LIMIT);
        let files = merge([claude_edit("a", "1", "2"), write("a", "x\ny\n")]);
        assert_eq!((files[0].kind, files[0].added, files[0].removed), (ChangeKind::Write, 2, 0), "the last version: the write");
        // Codex: add, update, delete.
        let add = FileDiff::whole("n.txt", ChangeKind::Add, "hi\n", DIFF_LIMIT);
        let upd = FileDiff::unified("n.txt", ChangeKind::Update, "@@ -1 +1 @@\n-hi\n+hello\n", DIFF_LIMIT);
        let del = FileDiff::whole("n.txt", ChangeKind::Delete, "hello\n", DIFF_LIMIT);
        let files = merge([add.clone(), upd.clone()]);
        assert_eq!((files[0].kind, files[0].added, files[0].removed), (ChangeKind::Add, 2, 1), "a new file stays new");
        assert!(merge([add.clone(), upd, del.clone()]).is_empty(), "created and deleted here");
        // Deleted, then created again: written over.
        let old = FileDiff::whole("o.txt", ChangeKind::Delete, "old\n", DIFF_LIMIT);
        let files = merge([old, FileDiff { path: "o.txt".into(), ..add }]);
        assert_eq!(files[0].kind, ChangeKind::Write);
        let files = merge([claude_edit("d", "a", "b"), FileDiff { path: "d".into(), ..del }]);
        assert_eq!((files[0].kind, files[0].removed), (ChangeKind::Delete, 1), "a deletion is what is left");
    }

    #[test]
    fn hunks_stop_at_the_limit_and_counts_stay_whole() {
        let big: String = (0..4000).map(|i| format!("line {i}\n")).collect();
        let one = FileDiff::whole("f", ChangeKind::Update, &big, DIFF_LIMIT);
        let files = merge([one.clone(), one.clone(), one]);
        assert!(files[0].cut && files[0].hunks.len() <= DIFF_LIMIT);
        assert_eq!(files[0].added, 12000);
    }

    #[test]
    fn failed_calls_changed_nothing_and_old_journals_read() {
        let entries = vec![
            started(1, "t1", vec![claude_edit("/p/a.rs", "a", "b")]),
            finished(2, "t1", true),
            started(3, "t2", vec![claude_edit("/p/b.rs", "a", "b")]),
            finished(4, "t2", false),
            started(5, "t3", vec![claude_edit("/p/c.rs", "a", "b")]),
            Entry { seq: 6, at: 0, item: Item::Agent { event: Event::ToolStarted { id: "t4".into(), tool: Tool::Edit { path: "d.txt".into(), diff: Some("@@ -1 +1 @@\n-a\n+b\n".into()), files: vec![] } } } },
        ];
        let paths: Vec<String> = edits(&entries).into_iter().map(|f| f.path).collect();
        assert_eq!(paths, ["/p/a.rs", "/p/c.rs", "d.txt"], "the denied edit is left out, the running one counts");
    }

    #[test]
    fn the_source_names_files_by_the_session_folder() {
        let ask = Ask { cwd: "/p".into(), focus: None, edits: vec![claude_edit("/p/src/a.rs", "a", "b"), claude_edit("./src/a.rs", "c", "d")] };
        let found = Journal.read(&ask).unwrap();
        assert_eq!((found.from, found.place), (Origin::Journal, Place::Folder("/p".into())));
        assert_eq!(found.files.len(), 1, "an absolute and a relative path of one file are one");
        assert_eq!((found.files[0].path.as_str(), found.files[0].added), ("src/a.rs", 2));
    }
}
