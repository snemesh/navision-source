// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! One session's journal: its entries in memory, its lines on disk.
//!
//! Streamed pieces join the entry they belong to, in memory and on disk:
//! an entry is written once it is complete (the next entry starts or
//! [`Journal::flush`]), so a long answer is one line, not thousands. An
//! entry still streaming is also written as it grows, so a crash loses
//! little: after [`FLUSH_EVERY`] bytes, then each time it has doubled
//! since it was last written (16, 32, 64 KB…), so the disk gets a few
//! times the entry's size, not its square. A later line with the same seq
//! replaces the earlier one when the journal is read ([`super::read`]).
//!
//! Big user messages and tool inputs are cut ([`cap::item`]) before they
//! are journaled or sent to clients, so both see the same.
//!
//! Only a window of the latest entries stays in memory ([`WINDOW_BYTES`]): a long session's older entries are on disk only, and
//! a client that asks for them gets the journal read back ([`Journal::covers`]).
//! The entry still streaming is never pushed out, and the latest plan is
//! kept apart ([`Journal::plan`]) for when its entry is.
//!
//! A journal nobody looks at is unloaded ([`Journal::unload`]): new entries
//! still get their seq and are written, and [`Journal::merge`] puts the
//! ones read back from disk in front of them.

use super::{
    cap::{self, Spill},
    tail,
    writer::Writer,
};
use nova_agent::{
    wire::{Entry, Item},
    Event, PlanItem,
};
use std::{borrow::Cow, path::PathBuf};

/// An entry still streaming is first written after this many bytes.
pub const FLUSH_EVERY: usize = 16 * 1024;
/// Bytes of a session's entries kept in memory, roughly ([`weight`]):
/// the window.
///
/// - Why: every session that runs or is watched keeps its journal in
///   memory, and a session of hours (thousands of tool calls, each output
///   up to [`cap::LIMIT`]) would keep hundreds of megabytes that nobody
///   reads; what is on the screen and what a reconnecting window asks for
///   (from its last seq) are the latest entries.
/// - What it cuts: nothing is lost. The oldest entries leave memory and
///   stay on disk; a client that asks for them gets the journal read back
///   on the writer thread ([`Journal::covers`]).
/// - Big work: a long session costs this much memory, not its length; the
///   entry still streaming stays whole however long it grows.
/// - Who sees it: the user, as a chat opened from its start taking a disk
///   read before it shows (the same as a chat that was asleep).
pub const WINDOW_BYTES: usize = 4 * 1024 * 1024;
/// Items held back while the agent's text streams ([`Journal::push`]), at most.
///
/// - Why: they are in memory only until the text ends, and a text that
///   never ends (a stuck stream) with a service that keeps talking into it
///   (checkpoints, limit readings, a voice that keeps mishearing) would
///   grow the list without end and lose it all in a crash.
/// - Why this many: room for the user's messages, service notes and a burst
///   of background updates while the parent writes. Large outputs are also
///   bounded by [`HELD_BYTES`], independently of the event count.
/// - What it cuts: nothing is lost. At the limit the journal is flushed:
///   the text so far is closed and written, the held items follow it in
///   the order they came. The rest of the agent's text then starts a new
///   entry, so in such a storm the message is shown in two parts around
///   them: the break this holding avoids, accepted here once per this
///   many items rather than at each.
/// - Who sees it: the user, as that break; the log gets a warning with the count.
const HELD_MAX: usize = 128;
/// Parallel agents can bring large outputs, not only short service notes.
/// Use the journal window's memory budget for held items too; crossing it
/// flushes them, retaining their output on disk rather than dropping events.
const HELD_BYTES: usize = WINDOW_BYTES;
/// What an entry costs beyond its texts (its JSON, ids, small fields).
const OVERHEAD: usize = 512;

pub struct Journal {
    /// `<state>/<id>.jsonl`.
    path: PathBuf,
    /// `<state>/<id>/out`: full output of long tool calls.
    out: PathBuf,
    writer: Writer,
    /// The latest entries, oldest first; trimmed in batches past the
    /// window (to three quarters of it), so it stays one slice.
    entries: Vec<Entry>,
    /// Every entry from this seq on is in `entries`; those before are on
    /// disk only.
    from: u64,
    /// The window is in memory: false once unloaded, until merged again
    /// (meanwhile `entries` hold only what came since the unload).
    loaded: bool,
    /// [`weight`] of `entries`.
    bytes: usize,
    /// The latest plan, also when its entry left the window.
    plan: Option<Vec<PlanItem>>,
    last_seq: u64,
    /// The last entry is still being streamed.
    open: Option<Open>,
    /// The messages and notes that came while the agent's text or
    /// reasoning was being streamed (said into its running turn):
    /// journaled after it, not inside it ([`Journal::push`]). On disk
    /// meanwhile as the journal's tail ([`tail`]).
    held: Vec<(Item, i64)>,
}

/// The entry being streamed.
#[derive(Default)]
struct Open {
    /// Bytes added since it was last written.
    unflushed: usize,
    /// Its length when it was last written: the next write waits until as
    /// much again has come.
    written: usize,
    /// Tool output that went past [`cap::LIMIT`].
    spill: Option<Spill>,
}

impl Journal {
    /// A journal with entries up to `last_seq` on disk; `whole` when there
    /// are none, so nothing is to be read.
    pub fn new(path: PathBuf, out: PathBuf, writer: Writer, last_seq: u64) -> Journal {
        let (from, loaded) = (last_seq + 1, last_seq == 0);
        Journal { path, out, writer, entries: Vec::new(), from, loaded, bytes: 0, plan: None, last_seq, open: None, held: Vec::new() }
    }

    /// The entries in memory: the window, or what came since an unload.
    /// Not what was said into the turn while the agent's words stream:
    /// that is held behind them ([`Journal::push`]). What asks what was said
    /// last — the person's latest words, the notes since them — reads
    /// [`Journal::seen`] (#1592).
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// Everything said, in order: the entries, then what is held behind the
    /// agent's streaming words with the seqs it gets when they end (the
    /// same as its lines on disk, [`Journal::write_held`]). Borrowed unless
    /// something is held; then a copy of the window, made only while the
    /// person speaks into the agent's words and asked only at the few points
    /// that weigh what they said (the quick voice, notes told ahead).
    pub fn seen(&self) -> Cow<'_, [Entry]> {
        if self.held.is_empty() {
            return Cow::Borrowed(&self.entries);
        }
        let held = self.held.iter().enumerate().map(|(n, (item, at))| {
            let mut item = item.clone();
            cap::item(&mut item);
            Entry { seq: self.last_seq + 1 + n as u64, at: *at, item }
        });
        Cow::Owned(self.entries.iter().cloned().chain(held).collect())
    }

    /// The window of the latest entries is in memory (not unloaded).
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Every entry after seq `after` is in memory.
    pub fn covers(&self, after: u64) -> bool {
        self.from <= after.saturating_add(1)
    }

    /// The latest plan the agent made, wherever its entry is.
    pub fn plan(&self) -> Option<&[PlanItem]> {
        self.plan.as_deref()
    }

    /// Push the oldest entries out once past the window, down to three
    /// quarters of it; the entry still streaming always stays.
    pub fn trim(&mut self) {
        if self.bytes <= WINDOW_BYTES {
            return;
        }
        let (mut bytes, mut cut) = (self.bytes, 0);
        while cut + 1 < self.entries.len() && bytes > WINDOW_BYTES * 3 / 4 {
            bytes = bytes.saturating_sub(weight(&self.entries[cut].item));
            cut += 1;
        }
        self.entries.drain(..cut);
        self.bytes = bytes;
        self.from = self.entries.first().map_or(self.last_seq + 1, |e| e.seq);
    }

    pub fn last_seq(&self) -> u64 {
        self.last_seq
    }

    /// Position of the next new entry, including positions already held behind streaming text.
    pub fn next_seq(&self) -> u64 {
        self.last_seq + self.held.len() as u64 + 1
    }

    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }

    /// Add `item`. Returns what attached clients get: new entries, or
    /// pieces with the seq of the entry they extend (none for tool output
    /// past the limit until it ends).
    pub fn push(&mut self, mut item: Item, at: i64) -> Vec<Entry> {
        let mut out = Vec::new();
        // What the service says into the turn while the agent writes (the
        // user's message, the words the voice cut off, its checkpoint): after
        // what it is writing. Between, the agent's message was two entries
        // cut mid-word around it («…или обор» · the user · «ванных ходов…»,
        // 13.11; «…в работа» · unheard · the user · checkpoints · «ющей
        // службе…», 14.11), in the chat and in what the voice read. Its
        // reasoning is kept whole the same way: one block, not two.
        if rides_text(&item) && self.agent_writes() {
            self.hold(item, at);
            let bytes: usize = self.held.iter().map(|(item, _)| weight(item)).sum();
            if self.held.len() >= HELD_MAX || bytes >= HELD_BYTES {
                let (held, seq) = (self.held.len(), self.last_seq);
                tracing::warn!(held, bytes, seq, "journal: held items exceed the budget, flushing; the text goes on as a new entry");
                return self.flush();
            }
            return out;
        }
        if self.open.is_some() {
            if self.joins(&item) {
                let out = self.extend(item, at);
                self.trim();
                return out;
            }
            out.extend(self.flush());
        }
        cap::item(&mut item);
        if let Item::Agent { event } = &mut item {
            self.spill_finished(event);
        }
        // A message the CLI gave up is no longer the agent's (#1684).
        if nova_agent::dropped::of(&item).is_some() {
            let before: usize = self.entries.iter().map(|e| weight(&e.item)).sum();
            nova_agent::dropped::take_back(&mut self.entries, &item);
            let after: usize = self.entries.iter().map(|e| weight(&e.item)).sum();
            self.bytes = self.bytes.saturating_sub(before.saturating_sub(after));
        }
        if let Item::Agent { event: Event::Plan { items } } = &item {
            self.plan = Some(items.clone());
        }
        self.last_seq += 1;
        if item.piece().is_some() {
            // An empty entry, and the piece goes in as any other.
            let mut empty = item.clone();
            set_text(&mut empty, String::new());
            self.bytes += weight(&empty);
            self.entries.push(Entry { seq: self.last_seq, at, item: empty });
            self.open = Some(Open::default());
            out.extend(self.extend(item, at));
        } else {
            let entry = Entry { seq: self.last_seq, at, item };
            self.bytes += weight(&entry.item);
            self.entries.push(entry.clone());
            self.write_last();
            out.push(entry);
        }
        self.trim();
        out
    }

    /// The weight of the last entry, before it changes.
    fn last_weight(&self) -> usize {
        self.entries.last().map_or(0, |e| weight(&e.item))
    }

    /// The last entry changed from weighing `before`.
    fn reweigh_last(&mut self, before: usize) {
        self.bytes = self.bytes.saturating_sub(before) + self.last_weight();
    }

    /// `item` is a piece of the entry being streamed.
    fn joins(&self, item: &Item) -> bool {
        let key = |i: &Item| i.piece().map(|(kind, id, _)| (kind, id.to_string()));
        self.entries.last().is_some_and(|last| key(item).is_some() && key(item) == key(&last.item))
    }

    /// Append a piece to the open entry.
    fn extend(&mut self, item: Item, at: i64) -> Vec<Entry> {
        let before = self.last_weight();
        let out = self.extend_open(item, at);
        self.reweigh_last(before);
        out
    }

    fn extend_open(&mut self, item: Item, at: i64) -> Vec<Entry> {
        let (Some(open), Some(last), Some((_, id, piece))) = (self.open.as_mut(), self.entries.last_mut(), item.piece()) else { return Vec::new() };
        if let Some(spill) = &mut open.spill {
            spill.more(piece);
            self.writer.append(spill.path.clone(), piece.to_string());
            return Vec::new();
        }
        let before = text(&last.item).len();
        let output = matches!(item, Item::Agent { event: Event::ToolOutput { .. } });
        if output && before + piece.len() > cap::LIMIT {
            let all = format!("{}{piece}", text(&last.item));
            // The clients already have `before` bytes: the start kept is at
            // least that, and they get the rest of it.
            let spill = Spill::new(self.out.join(cap::file_name(id)), &all, before);
            let head = spill.head().to_string();
            self.writer.create(spill.path.clone(), all);
            let fresh = head.get(before..).unwrap_or("").to_string();
            set_text(&mut last.item, head);
            open.spill = Some(spill);
            open.unflushed = 0;
            self.write_last();
            return if fresh.is_empty() { Vec::new() } else { vec![Entry { seq: self.last_seq, at, item: with_text(&item, fresh) }] };
        }
        last.item.extend(piece);
        open.unflushed += piece.len();
        if open.unflushed >= FLUSH_EVERY.max(open.written) {
            open.unflushed = 0;
            open.written = text(&last.item).len();
            self.write_last();
            self.write_held(0);
        }
        vec![Entry { seq: self.last_seq, at, item }]
    }

    /// Keep `item` until the text being streamed ends. It is on disk at
    /// once, after the text so far, as a line that waits ([`tail`]): the
    /// agent has heard it, and a service that stops mid-text must not
    /// forget it.
    fn hold(&mut self, item: Item, at: i64) {
        // The text so far goes first, once: what the agent had said when
        // the first of them came.
        if let (true, Some(open), Some(last)) = (self.held.is_empty(), self.open.as_mut(), self.entries.last()) {
            if open.unflushed > 0 {
                open.unflushed = 0;
                open.written = text(&last.item).len();
                self.write_last();
            }
        }
        self.held.push((item, at));
        self.write_held(self.held.len() - 1);
    }

    /// Write what is held from its `from`th on as the journal's tail, with
    /// the seqs they get when the text ends. After each copy of the text
    /// all of them again, so the file always ends with them.
    fn write_held(&self, from: usize) {
        for (n, (item, at)) in self.held.iter().enumerate().skip(from) {
            let mut item = item.clone();
            cap::item(&mut item);
            if let Some(line) = tail::line(&Entry { seq: self.last_seq + 1 + n as u64, at: *at, item }) {
                self.writer.append_line(self.path.clone(), line);
            }
        }
    }

    /// Write the entry still being streamed. Long tool output gets its end
    /// now: returned as a piece for the attached clients.
    pub fn flush(&mut self) -> Vec<Entry> {
        let mut out = self.close_open();
        for (item, at) in std::mem::take(&mut self.held) {
            out.extend(self.push(item, at));
        }
        out
    }

    /// The agent's words are being streamed: the last entry is open and is
    /// its text or its reasoning. A tool's output is not: nothing waits for it.
    fn agent_writes(&self) -> bool {
        let words = |e: &Entry| matches!(e.item, Item::Agent { event: Event::Text { .. } | Event::Thinking { .. } });
        self.open.is_some() && self.entries.last().is_some_and(words)
    }

    /// Write the entry still streaming, now whole.
    fn close_open(&mut self) -> Vec<Entry> {
        let Some(open) = self.open.take() else { return Vec::new() };
        let mut out = Vec::new();
        let before = self.last_weight();
        if let (Some(spill), Some(last)) = (open.spill, self.entries.last_mut()) {
            let rest = spill.rest();
            last.item.extend(&rest);
            out.push(Entry { seq: last.seq, at: last.at, item: with_text(&last.item, rest) });
        }
        self.reweigh_last(before);
        self.write_last();
        out
    }

    /// Free the entries; they stay on disk. Returns whether any were held.
    pub fn unload(&mut self) -> bool {
        self.flush();
        let held = !self.entries.is_empty();
        self.entries = Vec::new();
        self.bytes = 0;
        self.from = self.last_seq + 1;
        self.loaded = self.last_seq == 0;
        held
    }

    /// The entries read back from disk go in front of those in memory;
    /// for the same seq the one in memory is newer. All of them stay until
    /// [`Journal::trim`]: the clients that waited for them are served first.
    pub fn merge(&mut self, loaded: Vec<Entry>) {
        let mut all = loaded;
        // What is held was read back as entries after the text ([`tail`]):
        // here it is still to come.
        if !self.held.is_empty() {
            all.retain(|e| e.seq <= self.last_seq);
        }
        for entry in std::mem::take(&mut self.entries) {
            match all.last_mut() {
                Some(last) if last.seq == entry.seq => *last = entry,
                Some(last) if last.seq > entry.seq => {}
                _ => all.push(entry),
            }
        }
        self.last_seq = self.last_seq.max(all.last().map_or(0, |e| e.seq));
        // After the last seq is known: a piece left out keeps its seq taken.
        let live = self.open.as_ref().and(all.last().map(|e| e.seq));
        super::stitch::mend(&mut all, live);
        nova_agent::dropped::take_back_all(&mut all);
        let plan = all.iter().rev().find_map(|e| match &e.item {
            Item::Agent { event: Event::Plan { items } } => Some(items.clone()),
            _ => None,
        });
        self.plan = plan.or(self.plan.take());
        self.bytes = all.iter().map(|e| weight(&e.item)).sum();
        self.entries = all;
        // What is on disk is all there is.
        self.from = 1;
        self.loaded = true;
    }

    /// A finished tool's long output goes to its file and is cut here, a
    /// subagent's tool's too.
    fn spill_finished(&self, event: &mut Event) {
        match event {
            Event::Sub { event, .. } => self.spill_finished(event),
            Event::ToolFinished { id, output, .. } => {
                let path = self.out.join(cap::file_name(id));
                if let Some(short) = cap::cut(output, &path) {
                    self.writer.create(path, std::mem::replace(output, short));
                }
            }
            _ => {}
        }
    }

    fn write_last(&self) {
        let Some(entry) = self.entries.last() else { return };
        match serde_json::to_string(entry) {
            Ok(mut line) => {
                line.push('\n');
                self.writer.append_line(self.path.clone(), line);
            }
            Err(err) => tracing::warn!(%err, "cannot write the journal"),
        }
    }
}

/// What an entry roughly costs in memory: its big texts and [`OVERHEAD`].
fn weight(item: &Item) -> usize {
    OVERHEAD
        + match item {
            Item::User { text, .. } => text.len(),
            Item::Agent { event } => texts(event),
            _ => 0,
        }
}

/// The big texts of an event, a subagent's all the way in.
fn texts(event: &Event) -> usize {
    match event {
        Event::Sub { event, .. } => texts(event),
        Event::ToolFinished { output, .. } => output.len(),
        Event::Text { delta, .. } | Event::Thinking { delta, .. } | Event::ToolOutput { delta, .. } => delta.len(),
        _ => 0,
    }
}

/// The text of a piece item.
fn text(item: &Item) -> &str {
    item.piece().map_or("", |(_, _, t)| t)
}

fn set_text(item: &mut Item, text: String) {
    if let Item::Agent { event: Event::Text { delta, .. } | Event::Thinking { delta, .. } | Event::ToolOutput { delta, .. } } = item {
        *delta = text;
    }
}

fn with_text(item: &Item, text: String) -> Item {
    let mut item = item.clone();
    set_text(&mut item, text);
    item
}

/// An item that comes into the turn beside the agent's message and does not
/// end it: the user's words, what the voice cut off, a note the service
/// adds, a checkpoint, a limit reading, or a background agent/job update.
/// A subagent's step does not end the parent's message. The parent's own
/// steps (a tool, the end of its turn) do end it.
pub(super) fn rides_text(item: &Item) -> bool {
    match item {
        Item::User { .. } | Item::Unheard { .. } | Item::Quick { .. } | Item::Voice { .. } => true,
        Item::Agent { event } => matches!(event, Event::Checkpoint { .. } | Event::Limits(_) | Event::Sub { .. } | Event::Job(_)),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use crate::journal::{tests::scratch, Store};
    use crate::journal::{cap, entries::{weight, FLUSH_EVERY}};
    use nova_agent::{wire::Item, Event};

    fn text(id: &str, delta: &str) -> Item {
        Item::Agent { event: Event::Text { id: id.into(), delta: delta.into() } }
    }
    fn output(delta: &str) -> Item {
        Item::Agent { event: Event::ToolOutput { id: "t1".into(), delta: delta.into() } }
    }
    fn delta(item: &Item) -> &str {
        item.piece().unwrap().2
    }

    #[test]
    fn pieces_join_and_survive_a_reload() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(1);
        assert_eq!(j.push(Item::user("hi"), 1)[0].seq, 1);
        assert_eq!(j.push(text("m1", "Hel"), 2)[0].seq, 2);
        let piece = j.push(text("m1", "lo"), 3).remove(0);
        assert_eq!((piece.seq, piece.item), (2, text("m1", "lo")));
        assert_eq!(j.push(text("m2", "!"), 4)[0].seq, 3, "another message is another entry");
        j.push(Item::Agent { event: Event::TurnFinished { ok: true, error: None } }, 5);
        let reloaded = store.reload(1);
        let items: Vec<&Item> = reloaded.entries().iter().map(|e| &e.item).collect();
        assert_eq!(items, [&Item::user("hi"), &text("m1", "Hello"), &text("m2", "!"), &Item::Agent { event: Event::TurnFinished { ok: true, error: None } }]);
        assert_eq!(reloaded.last_seq(), 4);
    }

    /// 15.11 (#1684): Codex gave «Проверю, почему в рев» up for the quick
    /// phrase's note. The journal takes it back, in memory and read again.
    #[test]
    fn a_message_the_cli_gave_up_is_taken_back_and_stays_so_on_reload() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(1);
        j.push(Item::user("две одинаковые задачи?"), 1);
        j.push(text("m1", "Проверю, почему в рев"), 2);
        j.push(Item::Quick { text: "Про дубли в ревью смотрю.".into(), noted: true }, 3);
        let mark = Item::Agent { event: Event::Dropped { id: "m1".into() } };
        j.push(mark.clone(), 4);
        j.push(text("m2", "Это разные задачи."), 5);
        let said = |entries: &[nova_agent::wire::Entry]| entries.iter().filter_map(|e| e.item.piece().map(|p| p.2.to_string())).collect::<Vec<_>>();
        assert_eq!(said(&j.seen()), ["Это разные задачи."]);
        assert_eq!(j.entries()[1].item, mark, "its seq is the mark's now");
        j.flush();
        let reloaded = store.reload(1);
        assert_eq!(said(reloaded.entries()), ["Это разные задачи."]);
        assert_eq!(said(&crate::journal::read(&j.path())), ["Это разные задачи."]);
    }

    /// 13.11: the user spoke into the dispatcher's turn while it wrote
    /// «…потерянных или обор|ванных ходов не нашли.»: their message was
    /// #1592: what is held behind the streaming words is seen, in its place
    /// and with the seq it gets when they end; with nothing held, the
    /// entries themselves.
    #[test]
    fn what_is_held_behind_the_text_is_seen_with_the_seq_it_gets() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(5);
        j.push(Item::user("go"), 1);
        j.push(text("m", "Сейчас"), 2);
        assert!(matches!(j.seen(), std::borrow::Cow::Borrowed(_)), "nothing held: no copy");
        j.push(Item::user("стоп"), 3);
        j.push(Item::Unheard { text: "Сейчас".into(), cut: true, noted: false }, 4);
        j.push(text("m", " гляну"), 5);
        let seen: Vec<(u64, Item)> = j.seen().iter().map(|e| (e.seq, e.item.clone())).collect();
        assert_eq!(seen[..2], [(1, Item::user("go")), (2, text("m", "Сейчас гляну"))]);
        let held = seen[2..].to_vec();
        assert_eq!(held.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(), [3, 4]);
        let out = j.flush();
        assert_eq!(out.into_iter().map(|e| (e.seq, e.item)).collect::<Vec<_>>(), held, "the seqs seen are the seqs they get");
        assert_eq!(j.seen().iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }

    /// journaled between the two pieces, and the one message became two
    /// entries cut mid-word around it, in the chat and in the voice.
    #[test]
    fn a_message_said_while_the_agent_writes_comes_after_its_text_not_inside() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(4);
        j.push(Item::user("go"), 1);
        j.push(text("m", "Потерянных или обор"), 2);
        assert!(j.push(Item::user("Что значит?"), 3).is_empty(), "held while the text streams");
        let piece = j.push(text("m", "ванных ходов не нашли."), 4).remove(0);
        assert_eq!(piece.seq, 2, "the same entry goes on");
        let finished = Item::Agent { event: Event::TurnFinished { ok: true, error: None } };
        let out = j.push(finished.clone(), 5);
        let items: Vec<(u64, &Item)> = out.iter().map(|e| (e.seq, &e.item)).collect();
        assert_eq!(items, [(3, &Item::user("Что значит?")), (4, &finished)], "the message, then what ended the text");
        let reloaded = store.reload(4);
        let items: Vec<&Item> = reloaded.entries().iter().map(|e| &e.item).collect();
        assert_eq!(items, [&Item::user("go"), &text("m", "Потерянных или оборванных ходов не нашли."), &Item::user("Что значит?"), &finished]);
        // Held at a flush too (the turn stopped mid-text), and never while a tool's output streams.
        j.push(text("n", "Ещё"), 6);
        j.push(Item::user("Стоп"), 7);
        assert_eq!(j.flush().iter().map(|e| &e.item).collect::<Vec<_>>(), [&Item::user("Стоп")]);
        j.push(output("building"), 8);
        assert_eq!(j.push(Item::user("а это?"), 9).len(), 1, "a tool's output is no message to keep whole");
    }

    #[test]
    fn what_the_service_adds_beside_the_text_waits_for_its_end() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(7);
        let checkpoint = Item::Agent { event: Event::Checkpoint { id: "git:1".into() } };
        let unheard = Item::Unheard { text: "работа".into(), cut: true, noted: true };
        j.push(text("m", "Оба исправления уже включены в работа"), 1);
        for (item, at) in [(unheard.clone(), 2), (Item::user("Ну вот"), 3), (checkpoint.clone(), 4), (checkpoint.clone(), 5)] {
            assert!(j.push(item, at).is_empty(), "held while the agent writes");
        }
        let piece = j.push(text("m", "ющей службе."), 6);
        assert_eq!(piece[0].seq, 1, "the same entry goes on, not cut mid-word");
        let finished = Item::Agent { event: Event::TurnFinished { ok: true, error: None } };
        let out = j.push(finished.clone(), 7);
        let items: Vec<&Item> = out.iter().map(|e| &e.item).collect();
        assert_eq!(items, [&unheard, &Item::user("Ну вот"), &checkpoint, &checkpoint, &finished], "in the order they came, after the text");
    }

    /// The service stops while the agent writes and the user's words wait
    /// for the text's end: the agent has heard them, so the journal read
    /// back has them, after the text, and goes on from after them.
    #[test]
    fn what_waits_for_the_text_survives_the_service_stopping_mid_text() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(11);
        let unheard = Item::Unheard { text: "обор".into(), cut: true, noted: true };
        j.push(Item::user("go"), 1);
        j.push(text("m", "Потерянных или обор"), 2);
        assert!(j.push(unheard.clone(), 3).is_empty() && j.push(Item::user("Что значит?"), 4).is_empty());
        // A long piece: the text is written again, what waits after it.
        let long = "х".repeat(FLUSH_EVERY);
        assert_eq!(j.push(text("m", &long), 5)[0].seq, 2, "the text is not cut");
        // Read while the service runs (an older window asks): still to come.
        store.sync();
        j.merge(crate::journal::read(&j.path()));
        assert_eq!((j.last_seq(), j.entries().len()), (2, 2), "not entries yet here");
        // The service stops here: `j` is never flushed.
        let mut back = store.reload(11);
        let whole = text("m", &format!("Потерянных или обор{long}"));
        let items: Vec<(u64, &Item)> = back.entries().iter().map(|e| (e.seq, &e.item)).collect();
        assert_eq!(items, [(1, &Item::user("go")), (2, &whole), (3, &unheard), (4, &Item::user("Что значит?"))]);
        assert_eq!(back.last_seq(), 4);
        assert_eq!(back.push(Item::user("дальше"), 6)[0].seq, 5, "goes on after them");
        assert_eq!(store.reload(11).entries().iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3, 4, 5]);
    }

    #[test]
    fn what_waited_is_journaled_once_when_the_text_ends() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(12);
        j.push(text("m", "Нач"), 1);
        j.push(Item::user("а"), 2);
        j.push(Item::user("б"), 3);
        // Short text: it is on disk before the first that waits.
        let stopped = store.reload(12);
        assert_eq!(stopped.entries().iter().map(|e| &e.item).collect::<Vec<_>>(), [&text("m", "Нач"), &Item::user("а"), &Item::user("б")]);
        j.push(text("m", "ало."), 4);
        let finished = Item::Agent { event: Event::TurnFinished { ok: true, error: None } };
        j.push(finished.clone(), 5);
        let back = store.reload(12);
        let items: Vec<(u64, &Item)> = back.entries().iter().map(|e| (e.seq, &e.item)).collect();
        assert_eq!(items, [(1, &text("m", "Начало.")), (2, &Item::user("а")), (3, &Item::user("б")), (4, &finished)]);
        // A reader that does not know the waiting lines (an older service) sees the same.
        let raw = std::fs::read_to_string(store.dir().join("12.jsonl")).unwrap();
        let mut old: Vec<nova_agent::wire::Entry> = Vec::new();
        raw.lines().filter_map(|l| serde_json::from_str(l).ok()).for_each(|e| crate::journal::push_read(&mut old, e));
        assert_eq!(old, back.entries());
    }

    #[test]
    fn a_message_said_while_the_agent_thinks_comes_after_its_reasoning_not_inside() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(11);
        let thinking = |delta: &str| Item::Agent { event: Event::Thinking { id: "r".into(), delta: delta.into() } };
        j.push(Item::user("go"), 1);
        j.push(thinking("Сначала посмотрю жур"), 2);
        assert!(j.push(Item::user("И тесты"), 3).is_empty(), "held while the reasoning streams");
        assert_eq!(j.push(thinking("нал службы."), 4)[0].seq, 2, "the same entry goes on");
        // The answer ends the reasoning: the message is between them, each whole.
        let out = j.push(text("m", "Готово."), 5);
        let items: Vec<(u64, &Item)> = out.iter().map(|e| (e.seq, &e.item)).collect();
        assert_eq!(items, [(3, &Item::user("И тесты")), (4, &text("m", "Готово."))]);
        j.flush();
        let reloaded = store.reload(11);
        let items: Vec<&Item> = reloaded.entries().iter().map(|e| &e.item).collect();
        assert_eq!(items, [&Item::user("go"), &thinking("Сначала посмотрю журнал службы."), &Item::user("И тесты"), &text("m", "Готово.")]);
    }

    #[test]
    fn a_storm_of_held_items_flushes_the_journal_and_loses_nothing() {
        use crate::journal::entries::HELD_MAX;
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(12);
        j.push(text("m", "Начало"), 1);
        let said = |n: usize| Item::user(format!("реплика {n}"));
        for n in 1..HELD_MAX {
            assert!(j.push(said(n), 2).is_empty(), "held below the limit");
        }
        let out = j.push(said(HELD_MAX), 3);
        assert_eq!(out.len(), HELD_MAX, "at the limit all of them go out");
        assert!(out.iter().enumerate().all(|(n, e)| e.item == said(n + 1) && e.seq == n as u64 + 2), "in the order they came, after the text");
        assert!(j.held.is_empty());
        // The text goes on as a new entry, and holding starts again behind it.
        assert_eq!(j.push(text("m", " и конец"), 4)[0].seq, HELD_MAX as u64 + 2);
        assert!(j.push(said(0), 5).is_empty());
        j.flush();
        let reloaded = store.reload(12);
        let items: Vec<&Item> = reloaded.entries().iter().map(|e| &e.item).collect();
        // Read back, the torn message is whole again ([`super::super::stitch`]): its later piece joins the first.
        assert_eq!(items.len(), HELD_MAX + 2);
        assert_eq!((items[0], items[HELD_MAX + 1]), (&text("m", "Начало и конец"), &said(0)));
    }

    #[test]
    fn an_open_entry_is_written_on_flush() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(2);
        j.push(text("m", "partial"), 1);
        assert!(store.reload(2).entries().is_empty());
        j.flush();
        assert_eq!(store.reload(2).entries().len(), 1);
    }

    #[test]
    fn a_long_open_entry_is_written_as_it_grows_and_read_back_as_one() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(3);
        j.push(Item::user("go"), 1);
        let chunk = "x".repeat(FLUSH_EVERY / 2);
        for _ in 0..5 {
            j.push(text("m", &chunk), 2);
        }
        // Written at 16 and 32 KB; the last 8 KB are not on disk yet.
        store.sync();
        let lines = std::fs::read_to_string(store.dir().join("3.jsonl")).unwrap().lines().count();
        let reloaded = store.reload(3);
        assert_eq!((lines, reloaded.entries().len(), reloaded.last_seq()), (3, 2, 2), "a later line of the same seq replaces the earlier");
        assert_eq!(delta(&reloaded.entries()[1].item).len(), 2 * FLUSH_EVERY);
        j.push(Item::Agent { event: Event::TurnFinished { ok: true, error: None } }, 3);
        let reloaded = store.reload(3);
        assert_eq!(reloaded.entries().iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(delta(&reloaded.entries()[1].item).len(), 5 * chunk.len());
    }

    #[test]
    fn long_tool_output_goes_to_a_file_and_the_journal_keeps_both_ends() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(4);
        let chunk = "o".repeat(16 * 1024);
        let mut sent = 0;
        for n in 0..10 {
            let piece = if n == 9 { format!("{chunk}END") } else { chunk.clone() };
            sent += j.push(output(&piece), 1).iter().map(|e| delta(&e.item).len()).sum::<usize>();
        }
        assert_eq!(sent, cap::LIMIT, "clients get pieces up to the limit, then nothing until it ends");
        let end = j.push(Item::Agent { event: Event::ToolFinished { id: "t1".into(), ok: true, output: "x".repeat(cap::LIMIT + 1) } }, 2);
        assert_eq!(end.len(), 2, "the end of the output, then the finished tool");
        assert!(delta(&end[0].item).ends_with("END") && delta(&end[0].item).contains("пропущено"));
        let Item::Agent { event: Event::ToolFinished { output, .. } } = &end[1].item else { panic!() };
        assert!(output.len() < cap::LIMIT + 200 && output.contains("t1.log"));
        store.sync();
        let full = std::fs::read_to_string(store.dir().join("4/out/t1.log")).unwrap();
        assert_eq!(full.len(), cap::LIMIT + 1, "the finished tool's output replaces the streamed one");
        let kept = store.reload(4);
        let streamed = delta(&kept.entries()[0].item);
        // The start kept is what the clients already had: the whole limit.
        assert!(streamed.starts_with(&"o".repeat(cap::LIMIT)) && streamed.ends_with("END") && streamed.len() < cap::LIMIT + cap::KEEP + 200);
    }

    #[test]
    fn what_a_subagent_did_is_cut_and_weighed_as_the_agents_own() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(5);
        let sub = |event| Item::Agent { event: Event::Sub { parent: "call".into(), event: Box::new(event) } };
        let done = j.push(sub(Event::ToolFinished { id: "s1".into(), ok: true, output: "x".repeat(8 * cap::LIMIT) }), 1);
        let Item::Agent { event: Event::Sub { event, .. } } = &done[0].item else { panic!() };
        let Event::ToolFinished { output, .. } = &**event else { panic!() };
        assert!(output.len() < cap::LIMIT + 200 && output.contains("s1.log"), "{} bytes kept", output.len());
        store.sync();
        assert_eq!(std::fs::read_to_string(store.dir().join("5/out/s1.log")).unwrap().len(), 8 * cap::LIMIT, "the whole of it is in its file");
        let piece = j.push(sub(Event::Text { id: "m".into(), delta: "я".repeat(cap::ITEM_LIMIT) }), 2);
        let Item::Agent { event: Event::Sub { event, .. } } = &piece[0].item else { panic!() };
        let Event::Text { delta, .. } = &**event else { panic!() };
        assert!(delta.len() < cap::ITEM_LIMIT + 200 && delta.contains("пропущено"), "{} bytes kept", delta.len());
        assert!(weight(&piece[0].item) > cap::ITEM_LIMIT / 2, "its text counts toward what memory holds");
    }

    #[test]
    fn a_client_sees_the_same_long_output_live_as_read_back() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(6);
        // 60 KB reach the client before a piece crosses the limit.
        let mut live = String::new();
        for n in 0..8 {
            let piece = format!("{n}").repeat(10 * 1024);
            live.extend(j.push(output(&piece), 1).iter().map(|e| delta(&e.item).to_string()));
        }
        live.extend(j.flush().iter().map(|e| delta(&e.item).to_string()));
        let reloaded = store.reload(6);
        let kept = delta(&reloaded.entries()[0].item);
        assert_eq!(live, kept, "no text twice, the same count left out");
        assert!(kept.starts_with(&"0".repeat(10 * 1024)) && kept.ends_with(&"7".repeat(10 * 1024)));
        assert!(kept.contains("пропущено 0 КБ"), "60 KB kept at the start, the last 20 at the end: nothing left out");
    }

    #[test]
    fn a_long_answer_costs_the_disk_a_few_times_its_size() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(7);
        let chunk = "z".repeat(1024);
        for _ in 0..2048 {
            j.push(text("m", &chunk), 1);
        }
        j.flush();
        store.sync();
        let written = std::fs::metadata(store.dir().join("7.jsonl")).unwrap().len() as usize;
        assert!(written < 4 * 2048 * 1024, "{written} bytes for a 2 MB answer");
        assert_eq!(delta(&store.reload(7).entries()[0].item).len(), 2048 * 1024);
    }

    #[test]
    fn a_big_user_message_is_journaled_cut_and_sent_cut() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(8);
        let sent = j.push(Item::user("я".repeat(cap::ITEM_LIMIT)), 1);
        let Item::User { text, .. } = &sent[0].item else { panic!() };
        assert!(text.len() < cap::ITEM_LIMIT + 100);
        assert_eq!(store.reload(8).entries()[0].item, sent[0].item);
    }

    #[test]
    fn an_unloaded_journal_goes_on_and_merges_with_the_disk() {
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(5);
        j.push(Item::user("a"), 1);
        j.push(text("m", "b"), 2);
        assert!(j.unload() && !j.is_loaded() && j.entries().is_empty());
        j.push(Item::user("c"), 3);
        j.push(text("m2", "d"), 4);
        assert_eq!(j.last_seq(), 4);
        store.sync();
        j.merge(crate::journal::read_lines(&j.path()));
        assert!(j.is_loaded() && j.covers(0));
        let items: Vec<&Item> = j.entries().iter().map(|e| &e.item).collect();
        assert_eq!(items, [&Item::user("a"), &text("m", "b"), &Item::user("c"), &text("m2", "d")]);
    }

    #[test]
    fn memory_keeps_a_window_of_the_latest_entries_and_the_latest_plan() {
        use crate::journal::entries::WINDOW_BYTES;
        use nova_agent::{PlanItem, PlanStatus};
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(9);
        let plan = vec![PlanItem { text: "собрать".into(), status: PlanStatus::Pending }];
        j.push(Item::Agent { event: Event::Plan { items: plan.clone() } }, 1);
        let text = "ж".repeat(1024);
        let total = WINDOW_BYTES / text.len() + 10;
        for _ in 0..total {
            j.push(Item::user(text.clone()), 2);
        }
        let first = j.entries()[0].seq;
        assert!(j.bytes <= WINDOW_BYTES && j.bytes > WINDOW_BYTES / 2, "{} bytes kept: trimmed in a batch", j.bytes);
        assert!(j.entries().len() < total && j.last_seq() == total as u64 + 1);
        assert_eq!(j.bytes, j.entries().iter().map(|e| weight(&e.item)).sum::<usize>(), "the running count is right");
        assert!(j.covers(first - 1) && !j.covers(first - 2), "older entries are on disk only");
        assert_eq!(j.plan(), Some(plan.as_slice()), "the plan outlives its entry");
        assert_eq!(store.reload(9).entries().len(), total + 1, "the disk has them all");
    }

    #[test]
    fn the_entry_still_streaming_is_never_pushed_out() {
        use crate::journal::entries::WINDOW_BYTES;
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(10);
        for n in 0..10 {
            j.push(Item::user(format!("m{n}")), 1);
        }
        let chunk = "x".repeat(64 * 1024);
        for _ in 0..(WINDOW_BYTES / chunk.len() + 2) {
            assert_eq!(j.push(text("m", &chunk), 2)[0].seq, 11, "the pieces join one entry");
        }
        assert_eq!(j.entries().len(), 1, "the older ones went out for it");
        assert!(delta(&j.entries()[0].item).len() > WINDOW_BYTES);
        assert!(j.covers(10) && !j.covers(9));
        assert!(j.covers(u64::MAX), "only what comes from now on (nova-ctl agent dispatch)");
    }
}
