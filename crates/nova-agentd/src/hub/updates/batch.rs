// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Keep each update's origin until its CLI actually accepts the message.
//! A reader may switch profiles before the first delivery or a retry.

use super::{Change, JournalEvent, Line, Metadata, Source, Updates, GAP};
use crate::hub::{board::Boards, Hub};
use nova_agent::board::digest::Reader;
use nova_agent::wire::Role;
use std::time::Instant;

impl Line {
    pub(super) fn plain(text: String) -> Self { Self { task: 0, text, meta: Metadata::default() } }

    pub(super) fn scoped(&self) -> bool { self.meta.words_from.is_some() || matches!(&self.meta.source, Some(Source::Board(_))) }

    fn for_reader<'a>(&'a self, reader: &Reader<'_>, boards: &Boards) -> std::borrow::Cow<'a, str> {
        if let Some(Source::Board(note)) = &self.meta.source {
            return note.for_reader(&self.text, reader, boards);
        }
        if self.meta.words_from.as_ref().is_some_and(|a| !reader.reads(a)) {
            return format!("{}: {}", super::head(self.task, ""), crate::words::decisions::waits_elsewhere()).into();
        }
        self.text.as_str().into()
    }
}

pub(in crate::hub) struct Batch(Vec<Line>);

impl Batch {
    fn single_result(&self) -> Option<(u64, u64)> {
        let [row] = self.0.as_slice() else { return None };
        if row.scoped() { return None; }
        match &row.meta.source {
            Some(Source::Journal(JournalEvent { seq, change: Change::Finished })) => Some((row.task, *seq)),
            _ => None,
        }
    }

    /// Several tasks can finish while their dispatcher is busy. Keep that batch a short overview;
    /// when just one result needs review, deliver its report at the existing task_status limit.
    pub(in crate::hub) fn for_session(&self, hub: &Hub, id: u64) -> String {
        let slot = &hub.sessions[&id];
        let reader = Reader { session: Some(id), profile: slot.info.profile.as_deref() };
        let result = self.single_result().filter(|_| slot.info.role == Role::Dispatcher);
        match result.and_then(|(task, seq)| hub.review_line(id, task, seq)) {
            Some(report) => format!("{}\n{report}", nova_agent::words::updates()),
            None => self.message(reader, &hub.boards),
        }
    }

    pub(in crate::hub) fn message(&self, reader: Reader<'_>, boards: &Boards) -> String {
        let mut message = nova_agent::words::updates().to_string();
        for line in &self.0 {
            message.push('\n');
            message.push_str(&line.for_reader(&reader, boards));
        }
        message
    }

    /// Scribe reminders appended to the message ride with the same retry.
    pub(in crate::hub) fn appended(&mut self, suffix: &str) {
        self.0.extend(suffix.lines().filter(|s| !s.is_empty()).map(|s| Line::plain(s.into())));
    }
}

impl Updates {
    /// Assemble an eligible batch in delivery order. No string is flattened
    /// across source boundaries, including board notes containing newlines.
    pub(in crate::hub) fn take_batch(&mut self, now: Instant) -> Option<Batch> {
        if !self.wakes() || self.stuck || self.told.is_some_and(|at| now < at + GAP) { return None; }
        self.told = Some(now);
        self.kept.closed.clear();
        self.kept.waits.clear();
        let own = self.kept.own.take();
        let applied = self.kept.applied.take();
        let ci = self.kept.ci.take();
        let round = self.kept.round.take();
        let dropped = std::mem::take(&mut self.kept.dropped);
        let dropped = (dropped > 0).then(|| crate::words::tasks::dropped(dropped));
        let mut rows = std::mem::take(&mut self.untold);
        rows.extend(own.into_iter().chain(applied).chain(ci).chain(round).chain(dropped).map(Line::plain));
        rows.append(&mut self.said);
        rows.append(&mut self.lines);
        rows.append(&mut self.warnings);
        Some(Batch(rows))
    }

    /// Render the `texts` command's standalone queue and test fixtures. Live receivers use their own reader and board.
    pub(crate) fn take(&mut self, now: Instant) -> Option<String> {
        let batch = self.take_batch(now)?;
        Some(batch.message(Reader { session: None, profile: None }, &Boards::default()))
    }

    /// A failed send waits for another event. The original rows are still
    /// available for an access check if the next CLI runs elsewhere.
    pub(in crate::hub) fn put_back(&mut self, mut batch: Batch) {
        batch.0.append(&mut self.untold);
        self.untold = batch.0;
        self.stuck = true;
    }

    /// A CLI still preparing may fail before it takes the message (#1716).
    pub(in crate::hub) fn handed(&mut self, mut batch: Batch) {
        match &mut self.starting {
            Some(before) => before.0.append(&mut batch.0),
            None => self.starting = Some(batch),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_observers_queued_wait_and_its_retry_carry_the_original_server() {
        let mut queue = Updates::default();
        let author = nova_agent::board::Author { session: Some(4), profile: None };
        let reader = Reader { session: Some(2), profile: None };
        let other = Reader { session: Some(2), profile: Some("другой сервер") };
        let boards = Boards::default();
        queue.note_wait(4, "чужой вопрос, вывод проверки".into(), Some(author));
        let now = Instant::now();
        let batch = queue.take_batch(now).unwrap();
        assert!(batch.message(reader, &boards).contains("вывод проверки"));
        queue.handed(batch);
        assert!(queue.unheard());
        let mut restored: Updates = serde_json::from_slice(&serde_json::to_vec(&queue).unwrap()).unwrap();
        let batch = restored.take_batch(now).unwrap();
        let hidden = batch.message(other, &boards);
        assert!(hidden.contains(&super::super::head(4, "")) && !hidden.contains("чужой") && !hidden.contains("проверки"), "{hidden}");
    }
}
