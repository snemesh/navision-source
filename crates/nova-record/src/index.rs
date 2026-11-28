// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The frames folder of a recording, as the compositor writes it and
//! readers read it: `frame-<ms>.png` per frame and `frames.jsonl`, one
//! [`Entry`] a line, in the order taken.
//!
//! A frame is either a key frame — the whole picture — or only the part
//! that changed since the frame before, at `x, y` of the picture. A
//! pointer that moves costs a few kilobytes, not a whole screen; key
//! frames now and then let a player jump anywhere quickly.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// The index of a frames folder.
pub const INDEX: &str = "frames.jsonl";
/// The summary written when the recording ends.
pub const SUMMARY: &str = "recording.json";

/// One frame of a recording.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Milliseconds from the start of the recording.
    pub t: u64,
    /// The PNG, a file name in the frames folder.
    pub file: String,
    /// Where the picture goes, in pixels of the whole frame.
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
    /// The whole frame (`x`, `y` are 0 and `w`, `h` its size).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub key: bool,
}

impl Entry {
    /// The name of the frame taken `t` ms in. Seven digits: sorted by name is sorted by time only for the first
    /// 2 h 46 min; the order is the index's, never the names'.
    pub fn file_name(t: u64) -> String {
        format!("frame-{t:07}.png")
    }

    /// One line of `frames.jsonl`.
    pub fn line(&self) -> String {
        let mut line = serde_json::to_string(self).unwrap_or_default();
        line.push('\n');
        line
    }
}

/// The frames of the folder `dir`, in the order taken. Lines that do not
/// parse (one cut short by a crash) are skipped; frames whose time goes
/// back are dropped, so times always increase.
pub fn read(dir: &Path) -> std::io::Result<Vec<Entry>> {
    Ok(parse(&std::fs::read_to_string(dir.join(INDEX))?))
}

/// [`read`] on the text of an index.
pub fn parse(text: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for entry in text.lines().filter_map(|l| serde_json::from_str::<Entry>(l).ok()) {
        if entries.last().is_none_or(|last| entry.t > last.t) {
            entries.push(entry);
        }
    }
    // Before the first key frame there is nothing to draw on.
    let first_key = entries.iter().position(|e| e.key).unwrap_or(entries.len());
    entries.drain(..first_key);
    entries
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(t: u64, key: bool) -> Entry {
        Entry { t, file: Entry::file_name(t), x: 0, y: 0, w: 4, h: 3, key }
    }

    #[test]
    fn names_sort_by_time() {
        assert_eq!(Entry::file_name(12_345), "frame-0012345.png");
        assert!(Entry::file_name(999) < Entry::file_name(1000));
    }

    #[test]
    fn the_index_reads_back_in_order_from_the_first_key_frame() {
        let mut text = String::new();
        for e in [entry(5, false), entry(10, true), entry(20, false), entry(15, false), entry(30, true)] {
            text.push_str(&e.line());
        }
        text.push_str("{\"t\":40,\"fi"); // cut short
        let back = parse(&text);
        assert_eq!(back.iter().map(|e| e.t).collect::<Vec<_>>(), [10, 20, 30], "a delta before any key frame and a time going back are dropped");
        assert!(back[0].key && !back[1].key);
        assert!(!entry(1, false).line().contains("key"), "deltas leave key out");
    }
}
