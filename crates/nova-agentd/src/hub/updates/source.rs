// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! A queued update's origin and the last event accepted from each ordered
//! source. The hub commits each journal and each project's notes in order.

use super::Attention;
use nova_agent::board::{digest::Reader, Author, Kind, Note};
use nova_agent::words::board as w;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::hub) enum Change { Plan, Card, Finished, Failed }

impl Change {
    pub(in crate::hub) fn attention(self) -> Attention {
        match self { Self::Plan => Attention::WithNext, _ => Attention::Wake }
    }
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub(in crate::hub) struct JournalEvent {
    pub seq: u64,
    pub change: Change,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Source {
    /// `Line::task` and this sequence identify the entry in the task's journal.
    Journal(JournalEvent),
    Board(BoardNote),
}

/// A board event keeps the origin of its rendered words. Changing the
/// recipient's model server while it waits must change what the server hears.
#[derive(Serialize, Deserialize)]
pub(in crate::hub) struct BoardNote {
    project: String,
    note: u64,
    revision: u64,
    kind: Kind,
    #[serde(default)]
    author: Author,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    for_items: Vec<String>,
    #[serde(default)]
    shown: Option<bool>,
}

impl BoardNote {
    pub(in crate::hub) fn new(project: &str, note: &Note, revision: u64, shown: bool) -> Self {
        Self {
            project: project.into(), note: note.id, revision, kind: note.kind, author: note.author.clone(),
            for_items: note.for_items.clone(), shown: Some(shown),
        }
    }

    pub(in crate::hub) fn wakes(&self) -> bool { matches!(self.kind, Kind::Contract | Kind::Finding) }

    pub(in crate::hub) fn line(&self, title: &str, text: Option<&str>) -> String {
        let who = match self.author.session {
            Some(id) => super::head(id, if text.is_some() { title } else { "" }),
            None => w::the_user().to_string(),
        };
        let kind = match self.kind {
            Kind::Decision => w::decision(),
            Kind::Contract => w::contract(),
            Kind::Finding => w::finding(),
            Kind::Unknown => w::note(),
        };
        let mut what = format!("{kind} #{}", self.note);
        if !self.for_items.is_empty() {
            what.push(' ');
            what.push_str(&w::for_works(&self.for_items.join(", ")));
        }
        let words = text.map_or_else(|| w::hidden().to_string(), |s| format!("«{s}»"));
        crate::words::board::noted(&who, &what, &words)
    }

    pub(super) fn for_reader<'a>(&self, saved: &'a str, reader: &Reader<'_>, boards: &crate::hub::board::Boards) -> std::borrow::Cow<'a, str> {
        let Some(shown) = self.shown else {
            // Early source-only rows may still identify the note in the board snapshot.
            let Some(note) = boards.note(&self.project, self.note) else { return format!("#{} {}", self.note, w::hidden()).into() };
            let reads = reader.reads(&note.author);
            return Self::new(&self.project, note, self.revision, reads).line("", reads.then_some(note.text.as_str())).into();
        };
        let reads = reader.reads(&self.author);
        if reads == shown { return saved.into(); }
        let text = if reads { boards.note(&self.project, self.note).filter(|n| n.author == self.author).map(|n| n.text.as_str()) } else { None };
        self.line("", text).into()
    }
}

/// One position per observed open task or project, independent of whether a
/// line is still pending. Replaying that event after delivery cannot wake twice.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Seen {
    #[serde(default, with = "journal_positions", skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) journal: BTreeMap<u64, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) board: BTreeMap<String, u64>,
}

impl Seen {
    pub fn is_empty(&self) -> bool { self.journal.is_empty() && self.board.is_empty() }

    pub fn accept(&mut self, task: u64, source: &Source) -> bool {
        let (last, next) = match source {
            Source::Journal(e) => (self.journal.entry(task).or_default(), e.seq),
            Source::Board(n) => (self.board.entry(n.project.clone()).or_default(), n.note),
        };
        if next <= *last { return false; }
        *last = next;
        true
    }
}

/// Numeric task IDs remain JSON numbers in the flattened promises record.
mod journal_positions {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::collections::BTreeMap;

    pub(super) fn serialize<S: Serializer>(positions: &BTreeMap<u64, u64>, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(positions)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<u64, u64>, D::Error> {
        Ok(Vec::<(u64, u64)>::deserialize(deserializer)?.into_iter().collect())
    }
}
