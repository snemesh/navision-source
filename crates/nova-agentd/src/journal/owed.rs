// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Writes the disk refused, kept on the writer thread until it takes them
//! (#1128): a journal line, a description, a tool's output are not dropped
//! when the disk says no (no space left, a folder gone read-only, no
//! descriptors left). The writer gives them to the disk again, in the
//! order sent, before anything newer to the same file; a journal read back
//! meanwhile gets them after what is on disk ([`super::writer`]). So what a
//! chat said is lost only if the service stops before the disk is well.
//!
//! A write that replaces the whole file (a description saved, a tool's
//! output file made) makes those owed to that file before it moot.
//!
//! Owed bytes have a bound ([`OWED_BYTES`]); past it a refused write is
//! dropped and counted, as before this module, and so are the later ones
//! to that file until the disk takes it again: what is kept of a file is
//! all it was sent up to the first drop, with no hole in its middle.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

/// Bytes of refused writes kept for all files together.
///
/// - Why: a disk refused for hours under a working agent would keep all
///   its output in memory; the service must not grow without end because
///   the disk is full.
/// - What it cuts: past it, a newly refused write is dropped (logged, with
///   how many) as every refused write was before #1128. The chat already
///   says it is not written ([`super::Trouble`]).
/// - Big work: a journal line is at most 256 KB (`cap`), a session's window
///   in memory 4 MB ([`super::entries::WINDOW_BYTES`]); 64 MB keeps hours of several
///   chats' lines. A tool's output past 256 KB goes to its own file and
///   counts here too: a few huge outputs may fill it, and the journal lines
///   after them are what is dropped then.
/// - Who sees it: nobody while the service runs on; after a restart with
///   the disk still refusing, the chat lacks what was said meanwhile.
pub const OWED_BYTES: usize = 64 * 1024 * 1024;

/// How a write goes to its file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum How {
    /// Replace the file whole or not at all, only the user's: a description.
    Save,
    /// Write the file anew.
    Create,
    /// Append as it is (full tool output).
    Append,
    /// Append a line to a file of lines (a journal).
    Line,
}

impl How {
    /// The write replaces whatever the file held.
    fn replaces(self) -> bool {
        matches!(self, How::Save | How::Create)
    }
}

/// One write to a file.
pub(super) struct Put {
    pub bytes: Vec<u8>,
    pub how: How,
}

/// The refused writes by file, oldest first.
#[derive(Default)]
pub(super) struct Owed {
    files: HashMap<PathBuf, Vec<Put>>,
    bytes: usize,
    /// Writes dropped past [`OWED_BYTES`], by file, since it was last written.
    dropped: HashMap<PathBuf, usize>,
}

impl Owed {
    /// Keep `put`, refused for `path`. False: dropped past the bound, and
    /// so is every later write to `path` until it takes one again — the
    /// lines kept do not skip one in their middle.
    pub(super) fn keep(&mut self, path: &Path, put: Put) -> bool {
        if put.how.replaces() {
            self.forget(path);
            self.dropped.remove(path);
        }
        if self.dropped.contains_key(path) || self.bytes + put.bytes.len() > OWED_BYTES {
            *self.dropped.entry(path.to_path_buf()).or_default() += 1;
            return false;
        }
        self.bytes += put.bytes.len();
        self.files.entry(path.to_path_buf()).or_default().push(put);
        true
    }

    /// A write that replaces `path` whole comes: what was owed to it is moot.
    pub(super) fn moot(&mut self, path: &Path, how: How) {
        if how.replaces() {
            self.forget(path);
        }
    }

    /// The writes owed to `path`, taken out to be written; what is not
    /// written goes back with [`Owed::put_back`].
    pub(super) fn take(&mut self, path: &Path) -> Vec<Put> {
        let puts = self.files.remove(path).unwrap_or_default();
        self.bytes -= puts.iter().map(|p| p.bytes.len()).sum::<usize>();
        puts
    }

    /// Writes taken out and not written: back in front of any kept since.
    pub(super) fn put_back(&mut self, path: &Path, mut puts: Vec<Put>) {
        if puts.is_empty() {
            return;
        }
        self.bytes += puts.iter().map(|p| p.bytes.len()).sum::<usize>();
        let file = self.files.entry(path.to_path_buf()).or_default();
        puts.append(file);
        *file = puts;
    }

    /// Writes to `path` dropped past the bound since it was last written; forgets them.
    pub(super) fn dropped(&mut self, path: &Path) -> usize {
        self.dropped.remove(path).unwrap_or(0)
    }

    pub(super) fn has(&self, path: &Path) -> bool {
        self.files.contains_key(path)
    }

    /// The files something is owed to.
    pub(super) fn paths(&self) -> Vec<PathBuf> {
        self.files.keys().cloned().collect()
    }

    /// The lines owed to journal `path`, oldest first.
    pub(super) fn lines(&self, path: &Path) -> impl Iterator<Item = &[u8]> {
        self.files.get(path).into_iter().flatten().filter(|p| p.how == How::Line).map(|p| p.bytes.as_slice())
    }

    /// Bytes and writes owed in all.
    pub(super) fn size(&self) -> (usize, usize) {
        (self.bytes, self.files.values().map(Vec::len).sum())
    }

    /// Nothing is owed to `path` or any file under it any more (erased).
    pub(super) fn forget_under(&mut self, under: &Path) {
        let gone: Vec<PathBuf> = self.files.keys().filter(|p| p.starts_with(under)).cloned().collect();
        for path in gone {
            self.forget(&path);
        }
        self.dropped.retain(|p, _| !p.starts_with(under));
    }

    fn forget(&mut self, path: &Path) {
        drop(self.take(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(text: &str, how: How) -> Put {
        Put { bytes: text.as_bytes().to_vec(), how }
    }

    fn texts(owed: &mut Owed, path: &Path) -> Vec<String> {
        let puts = owed.take(path);
        let out = puts.iter().map(|p| String::from_utf8_lossy(&p.bytes).into_owned()).collect();
        owed.put_back(path, puts);
        out
    }

    #[test]
    fn writes_are_kept_in_order_and_a_whole_file_makes_earlier_ones_moot() {
        let (mut owed, a) = (Owed::default(), Path::new("/s/1.jsonl"));
        assert!(owed.keep(a, put("1\n", How::Line)));
        assert!(owed.keep(a, put("2\n", How::Line)));
        let taken = owed.take(a);
        assert!(owed.keep(a, put("3\n", How::Line)));
        owed.put_back(a, taken);
        assert_eq!(texts(&mut owed, a), ["1\n", "2\n", "3\n"], "taken back in front of what came meanwhile");
        assert_eq!(owed.lines(a).count(), 3);
        owed.keep(a, put("whole", How::Create));
        assert_eq!(texts(&mut owed, a), ["whole"]);
        assert_eq!(owed.size(), (5, 1));
    }

    #[test]
    fn past_the_bound_a_write_is_dropped_and_counted_and_an_erased_folder_owes_nothing() {
        let (mut owed, a, b) = (Owed::default(), Path::new("/s/1.jsonl"), Path::new("/s/1/out/x"));
        assert!(owed.keep(a, Put { bytes: vec![b'x'; OWED_BYTES], how: How::Line }));
        assert!(!owed.keep(a, put("more\n", How::Line)));
        owed.forget(a);
        assert!(!owed.keep(a, put("small\n", How::Line)), "after a drop, the later ones too: no hole in the middle");
        assert_eq!((owed.dropped(a), owed.dropped(a)), (2, 0), "counted, and forgotten once told");
        owed.forget(a);
        assert!(owed.keep(b, put("out", How::Append)));
        owed.forget_under(Path::new("/s/1"));
        assert!(!owed.has(b));
        assert_eq!(owed.size(), (0, 0));
    }
}
