// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The list of a session's digests (`digests/index.json`): each one's
//! stretch of the journal, its level and where it came from. Level 0 sums
//! up the journal; a digest of level `k + 1` gathers the chronicles of
//! [`FAN`] digests of level `k` ([`Index::rollup_due`]). The digests no
//! other one gathers cover the whole conversation in order ([`Index::cover`]).

use serde::{Deserialize, Serialize};

/// Digests of one level gathered into one of the level above. Why: the
/// chronicle a new session hears stays short however long the
/// conversation (each level is a quarter of the one below), and a level's
/// detail is one step down.
pub const FAN: usize = 4;

/// One digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Its number, from 1, across all levels.
    pub n: u32,
    /// 0: made from the journal; above: from the chronicles of its children.
    #[serde(default)]
    pub level: u8,
    /// The first and last seq of the journal it covers.
    pub from: u64,
    pub to: u64,
    /// The digests one level down it gathers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<u32>,
    /// The digest one level up that gathers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// Its file's name in the digests' folder.
    pub file: String,
    /// The stretch's conversation word for word, a file beside it (level 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stretch: Option<String>,
    /// The model that wrote it.
    #[serde(default)]
    pub by: String,
    /// When, in ms since the epoch.
    #[serde(default)]
    pub made: i64,
    /// Points of the state before that the model left out and the check
    /// put back ([`super::digest::check`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub restored: u32,
    /// References to seqs the journal does not have.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub doubtful: u32,
    /// The CLI session that had the conversation when it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// A session's digests, in the order made.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    #[serde(default)]
    pub records: Vec<Record>,
}

impl Index {
    /// The number the next digest gets.
    pub fn next(&self) -> u32 {
        self.records.iter().map(|r| r.n).max().unwrap_or(0) + 1
    }

    pub fn get(&self, n: u32) -> Option<&Record> {
        self.records.iter().find(|r| r.n == n)
    }

    /// The newest digest of the journal: its working state stands.
    pub fn latest(&self) -> Option<&Record> {
        self.records.iter().filter(|r| r.level == 0).max_by_key(|r| r.to)
    }

    /// Add `record`; its children are gathered by it from now on.
    pub fn add(&mut self, record: Record) {
        for child in &record.children {
            if let Some(r) = self.records.iter_mut().find(|r| r.n == *child) {
                r.parent = Some(record.n);
            }
        }
        self.records.retain(|r| r.n != record.n);
        self.records.push(record);
    }

    /// The oldest [`FAN`] digests of the lowest level that has that many
    /// no other one gathers: the next to gather, and their level.
    pub fn rollup_due(&self) -> Option<(u8, Vec<u32>)> {
        let top = self.records.iter().map(|r| r.level).max()?;
        (0..=top).find_map(|level| {
            let mut free: Vec<&Record> = self.records.iter().filter(|r| r.level == level && r.parent.is_none()).collect();
            free.sort_by_key(|r| r.from);
            (free.len() >= FAN).then(|| (level, free[..FAN].iter().map(|r| r.n).collect()))
        })
    }

    /// The digests no other one gathers, oldest first: the whole
    /// conversation, the old at the top levels, the recent at the bottom.
    pub fn cover(&self) -> Vec<&Record> {
        let mut free: Vec<&Record> = self.records.iter().filter(|r| r.parent.is_none()).collect();
        free.sort_by_key(|r| (r.from, std::cmp::Reverse(r.level)));
        free
    }

    /// A digest's file name: its level and number («L0-0007.md»).
    pub fn file_name(level: u8, n: u32) -> String {
        format!("L{level}-{n:04}.md")
    }

    /// The name of the file with a stretch's conversation word for word.
    pub fn stretch_name(from: u64, to: u64) -> String {
        format!("stretch-{from:05}-{to:05}.md")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(n: u32, level: u8, from: u64, to: u64) -> Record {
        Record {
            n,
            level,
            from,
            to,
            children: Vec::new(),
            parent: None,
            file: Index::file_name(level, n),
            stretch: None,
            by: "haiku".into(),
            made: 0,
            restored: 0,
            doubtful: 0,
            session: None,
        }
    }

    #[test]
    fn four_digests_of_a_level_are_gathered_one_level_up_and_the_cover_stays_whole() {
        let mut index = Index::default();
        assert_eq!((index.next(), index.rollup_due()), (1, None));
        for (n, from) in [(1, 1), (2, 101), (3, 201)] {
            index.add(record(n, 0, from, from + 99));
        }
        assert_eq!(index.rollup_due(), None, "three are not enough");
        index.add(record(4, 0, 301, 400));
        assert_eq!(index.rollup_due(), Some((0, vec![1, 2, 3, 4])));
        assert_eq!(index.latest().unwrap().n, 4);
        index.add(record(5, 0, 401, 500));
        index.add(Record { children: vec![1, 2, 3, 4], ..record(6, 1, 1, 400) });
        assert_eq!(index.get(2).unwrap().parent, Some(6));
        assert_eq!(index.rollup_due(), None, "one free digest of level 0 is left, one of level 1");
        let cover: Vec<u32> = index.cover().iter().map(|r| r.n).collect();
        assert_eq!(cover, [6, 5], "the gathered level for the old, the newest digest after it");
        assert_eq!(index.latest().unwrap().n, 5, "the state stands at the newest digest of the journal");
        assert_eq!(index.next(), 7);
        let json = serde_json::to_string(&index).unwrap();
        assert_eq!(serde_json::from_str::<Index>(&json).unwrap(), index);
        assert_eq!((Index::file_name(1, 6), Index::stretch_name(1, 400)), ("L1-0006.md".into(), "stretch-00001-00400.md".into()));
    }
}
