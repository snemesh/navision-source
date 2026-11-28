// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Compatible promises for old services and tools. The three ordered groups
//! keep their original `[task, text]` pairs; metadata follows those exact
//! positions, including two entries about the same task. Text is stored once.

use super::{Attention, Kept, Line, Metadata, Updates};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Groups<T> { lines: T, said: T, warnings: T }

struct Pairs<'a>(&'a [Line]);
struct Attributes<'a>(&'a [Line]);

impl Serialize for Pairs<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|l| (l.task, &l.text)))
    }
}

impl Serialize for Attributes<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|l| &l.meta))
    }
}

#[derive(Serialize)]
struct Writing<'a> {
    #[serde(flatten)]
    rows: Groups<Pairs<'a>>,
    wakes: bool,
    untold: Vec<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    untold_meta: Vec<(usize, u64, &'a Metadata)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    row_meta: Option<Groups<Attributes<'a>>>,
    #[serde(flatten)]
    kept: &'a Kept,
}

impl Updates {
    fn groups<'a, T>(&'a self, group: impl Fn(&'a [Line]) -> T) -> Groups<T> {
        Groups { lines: group(&self.lines), said: group(&self.said), warnings: group(&self.warnings) }
    }
}

impl Serialize for Updates {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let rows = !self.lines.is_empty() || !self.said.is_empty() || !self.warnings.is_empty();
        Writing {
            rows: self.groups(Pairs),
            wakes: self.wakes() || !self.kept.owed.is_empty(),
            untold: self.untold.iter().map(|l| l.text.as_str()).collect(),
            untold_meta: self.untold.iter().enumerate().filter(|(_, l)| l.scoped()).map(|(i, l)| (i, l.task, &l.meta)).collect(),
            row_meta: rows.then(|| self.groups(Attributes)),
            kept: &self.kept,
        }.serialize(serializer)
    }
}

#[derive(Deserialize)]
struct Reading {
    #[serde(flatten)]
    rows: Groups<Vec<(u64, String)>>,
    #[serde(default)]
    wakes: Option<bool>,
    #[serde(default)]
    untold: Vec<String>,
    #[serde(default)]
    untold_meta: Vec<(usize, u64, Metadata)>,
    #[serde(default)]
    row_meta: Groups<Vec<Metadata>>,
    #[serde(flatten)]
    kept: Kept,
}

impl<'de> Deserialize<'de> for Updates {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Reading { rows, wakes, row_meta, untold, untold_meta, kept } = Reading::deserialize(deserializer)?;
        // Files predating even the queue's wake flag are migrated by role in keep_open.
        let legacy = wakes.map(|w| if w { Attention::Wake } else { Attention::WithNext });
        let restore = |rows: Vec<(u64, String)>, metadata: Vec<Metadata>| {
            let mut attributes = metadata.into_iter();
            rows.into_iter().map(|(task, text)| {
                let mut meta = attributes.next().unwrap_or_default();
                meta.attention = meta.attention.or(legacy);
                Line { task, text, meta }
            }).collect()
        };
        let mut untold: Vec<Line> = untold.into_iter().map(Line::plain).collect();
        for (position, task, meta) in untold_meta {
            if let Some(row) = untold.get_mut(position) {
                row.task = task;
                row.meta = meta;
            }
        }
        Ok(Updates {
            untold,
            lines: restore(rows.lines, row_meta.lines),
            said: restore(rows.said, row_meta.said),
            warnings: restore(rows.warnings, row_meta.warnings),
            kept, ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::updates::{Change, JournalEvent, Source};
    use std::time::Instant;

    /// The shape consumed by earlier daemons and scripts/check-agentd-promises.
    #[derive(Deserialize)]
    struct Before {
        lines: Vec<(u64, String)>,
        said: Vec<(u64, String)>,
        warnings: Vec<(u64, String)>,
        wakes: bool,
        owed: Vec<(u64, String)>,
    }

    #[test]
    fn old_readers_get_pairs_and_new_readers_restore_each_rows_origin_and_attention() {
        let mut q = Updates::default();
        let result = JournalEvent { seq: 7, change: Change::Finished };
        let step = JournalEvent { seq: 12, change: Change::Plan };
        assert!(q.task_line(3, "проверено".into(), Attention::Wake, Some(result)));
        assert!(q.task_line(3, "следующий шаг".into(), Attention::WithNext, Some(step)));
        q.heard_quiet(4, "слова".into());
        q.warn_quiet(4, "решение".into());
        q.owe(5, "a");
        let saved = serde_json::to_vec(&q).unwrap();
        let old: Before = serde_json::from_slice(&saved).unwrap();
        assert!(old.wakes);
        assert_eq!(old.lines, [(3, "проверено".into()), (3, "следующий шаг".into())]);
        assert_eq!(old.said, [(4, "слова".into())]);
        assert_eq!(old.warnings, [(4, "решение".into())]);
        assert_eq!(old.owed, [(5, "a".into())]);
        let mut restored: Updates = serde_json::from_slice(&saved).unwrap();
        assert!(restored.lines[0].wakes() && !restored.lines[1].wakes());
        assert!(matches!(&restored.lines[1].meta.source, Some(Source::Journal(JournalEvent { seq: 12, change: Change::Plan }))));
        assert!(!restored.task_line(3, "повтор".into(), Attention::Wake, Some(result)));
        assert!(restored.take(Instant::now()).unwrap().contains("проверено\nследующий шаг"));
        assert_eq!(restored.take_owed(), [(5, "a".into())]);
        restored.warn_quiet(4, "к сведению".into());
        let saved = serde_json::to_vec(&restored).unwrap();
        assert!(!serde_json::from_slice::<Before>(&saved).unwrap().wakes);
        assert!(!serde_json::from_slice::<Updates>(&saved).unwrap().wakes());
    }
}
