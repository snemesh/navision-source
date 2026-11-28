// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Sessions on disk, in `$XDG_STATE_HOME/nova/agents`: `<id>.json`
//! describes a session, `<id>.jsonl` is its journal, one entry per line,
//! and `<id>/out/` holds the full output of long tool calls ([`cap`]);
//! `<id>/files/` the files given with messages ([`crate::files`]). A session
//! continued from a CLI's own starts with that session's chat ([`made`]).
//!
//! Reading happens when the service starts and when an unloaded journal is
//! opened again (on the writer thread); every write goes through the
//! writer thread ([`writer`]), so the hub never waits for the disk.

mod cap;
mod entries;
mod erase;
mod owed;
mod past;
mod stitch;
#[cfg(test)]
mod background;
mod tail;
mod writer;

pub use entries::Journal;
pub(crate) use cap::ITEM_LIMIT;
pub use erase::Gone;
pub use past::made;
#[cfg(test)]
pub use entries::WINDOW_BYTES;
pub use writer::{Trouble, Writer};

use nova_agent::wire::{Entry, SessionInfo};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Seek, SeekFrom},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meta {
    pub info: SessionInfo,
    pub closed: bool,
    /// Closed with session `with` (archived under it, `Hub::close_under`):
    /// «Вернуть» on that one brings this back too. `None`: closed on its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with: Option<u64>,
}

/// The hub's promises beside the sessions ([`Store::save_promises`]).
const PROMISES: &str = "promises.json";

pub struct Store {
    dir: PathBuf,
    writer: Writer,
}

impl Store {
    pub fn new(dir: PathBuf, writer: Writer) -> io::Result<Store> {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir)?;
        Ok(Store { dir, writer })
    }

    /// The session whose file `path` is: its description, its journal or
    /// its tools' output (`None`: a file of the service's own).
    pub fn session_of(&self, path: &Path) -> Option<u64> {
        let first = path.strip_prefix(&self.dir).ok()?.components().next()?;
        Path::new(first.as_os_str()).file_stem()?.to_str()?.parse().ok()
    }

    /// Every session that was not closed.
    pub fn load(&self) -> Vec<SessionInfo> {
        let mut out: Vec<SessionInfo> = metas(&self.dir).filter(|m| !m.closed).map(|m| m.info).collect();
        out.sort_by_key(|i| i.id);
        out
    }

    /// The closed sessions, the latest first, at most `max`, each with when
    /// it was archived (Unix ms): read on the writer thread once what was
    /// written before is on disk (a session closed a moment ago is there),
    /// handed to `done` there. A closed session's description is written
    /// last when it is closed, so the file's time is the archive's.
    pub fn closed(&self, max: usize, done: impl FnOnce(Vec<(SessionInfo, i64)>) + Send + 'static) {
        let dir = self.dir.clone();
        self.writer.after(move || {
            let mut out: Vec<(SessionInfo, i64)> = metas(&dir)
                .filter(|m| m.closed)
                .map(|m| {
                    let at = written_at(&dir.join(format!("{}.json", m.info.id))).unwrap_or(m.info.updated);
                    (m.info, at)
                })
                .collect();
            // The latest archived first, not the latest at work.
            out.sort_by_key(|(_, at)| std::cmp::Reverse(*at));
            out.truncate(max);
            done(out);
        });
    }

    /// The journals of the closed sessions, for a reader on a thread of
    /// its own (the search): the returned call reads the descriptions.
    pub fn closed_journals(&self) -> impl FnOnce() -> Vec<(u64, PathBuf)> + Send + 'static {
        let dir = self.dir.clone();
        move || metas(&dir).filter(|m| m.closed).map(|m| (m.info.id, dir.join(format!("{}.jsonl", m.info.id)))).collect()
    }

    /// Closed session `id`'s description, read on the writer thread as
    /// [`Store::closed`] does; `None`: no such session, or it is open.
    pub fn closed_one(&self, id: u64, done: impl FnOnce(Option<SessionInfo>) + Send + 'static) {
        let path = self.dir.join(format!("{id}.json"));
        self.writer.after(move || done(meta(&path).filter(|m| m.closed).map(|m| m.info)));
    }

    /// The closed sessions that went to the archive with session `root`
    /// ([`Meta::with`]), read on the writer thread as [`Store::closed`] does.
    pub fn closed_with(&self, root: u64, done: impl FnOnce(Vec<SessionInfo>) + Send + 'static) {
        let dir = self.dir.clone();
        self.writer.after(move || done(metas(&dir).filter(|m| m.closed && m.with == Some(root)).map(|m| m.info).collect()));
    }

    /// The highest session id ever given, closed sessions included, so that
    /// ids are never reused.
    pub fn last_id(&self) -> u64 {
        let erased = erase::last_erased(&self.dir);
        let Ok(dir) = fs::read_dir(&self.dir) else { return erased };
        dir.filter_map(Result::ok)
            .filter_map(|e| e.path().file_stem().and_then(|s| s.to_str()).and_then(|s| s.split('.').next().and_then(|n| n.parse().ok())))
            .max()
            .unwrap_or(0)
            .max(erased)
    }

    pub fn save(&self, info: &SessionInfo, closed: bool) {
        self.write(Meta { info: info.clone(), closed, with: None });
    }

    /// Session `info` goes to the archive; `with`: with that session ([`Meta::with`]).
    pub fn save_closed(&self, info: &SessionInfo, with: Option<u64>) {
        self.write(Meta { info: info.clone(), closed: true, with });
    }

    fn write(&self, meta: Meta) {
        let info = &meta.info;
        match serde_json::to_vec_pretty(&meta) {
            Ok(bytes) => self.writer.save(self.dir.join(format!("{}.json", info.id)), bytes),
            Err(err) => tracing::warn!(%err, id = info.id, "cannot save the session"),
        }
    }

    /// Where session `id`'s journal is.
    pub fn journal_path(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.jsonl"))
    }

    /// The journal of session `id`, not loaded: only its last seq is read
    /// (from the end of the file).
    pub fn journal(&self, id: u64) -> Journal {
        let path = self.dir.join(format!("{id}.jsonl"));
        let last = last_seq(&path);
        Journal::new(path, self.dir.join(id.to_string()).join("out"), self.writer.clone(), last)
    }

    /// Session `id`'s journal file, to read off the writer (after [`Store::after`]).
    pub fn journal_file(&self, id: u64) -> PathBuf {
        self.dir.join(format!("{id}.jsonl"))
    }

    /// Where session `id`'s own files are: what was attached to it, the
    /// conversation handed to another agent.
    pub fn files_dir(&self, id: u64) -> PathBuf {
        self.dir.join(id.to_string()).join("files")
    }

    /// A compatible non-entry envelope (phone delivery receipt), using the
    /// same append/retry/torn-line machinery as the session's own entries.
    pub fn append_extension(&self, path: PathBuf, line: String) {
        self.writer.append_line(path, line);
    }

    /// Atomically replace a small derived session record on the same ordered writer as its journal.
    pub fn save_record(&self, path: PathBuf, bytes: Vec<u8>) {
        self.writer.save(path, bytes);
    }

    /// Run `work` on the writer thread once the writes before are done.
    pub fn after(&self, work: impl FnOnce() + Send + 'static) {
        self.writer.after(work);
    }

    /// Read the journal at `path` once the writes before are done; `done`
    /// gets its entries on the writer thread.
    pub fn load_journal(&self, path: PathBuf, done: impl FnOnce(Vec<Entry>) + Send + 'static) {
        self.writer.load(path, done);
    }

    /// Write a journal made whole at once ([`made`]) to `path`, on the
    /// writer thread, before anything written after.
    pub fn write_journal(&self, path: PathBuf, lines: String) {
        self.writer.create(path, lines);
    }

    /// The limits of each account as last kept (`limits.json`); none
    /// when there is no file yet or it cannot be read.
    pub fn load_limits(&self) -> Vec<nova_agent::wire::AccountLimits> {
        fs::read_to_string(self.dir.join("limits.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    /// Keep the limits of each account, on the writer thread.
    pub fn save_limits(&self, limits: &[nova_agent::wire::AccountLimits]) {
        match serde_json::to_vec_pretty(limits) {
            Ok(bytes) => self.writer.save(self.dir.join("limits.json"), bytes),
            Err(err) => tracing::warn!(%err, "cannot save the limits"),
        }
    }

    /// What the hub promised and keeps over a restart (`promises.json`,
    /// [`crate::hub`]'s `promises`): none when there is no file yet.
    pub fn load_promises(&self) -> Option<Vec<u8>> {
        fs::read(self.dir.join(PROMISES)).ok()
    }

    /// Keep the hub's promises, on the writer thread.
    pub fn save_promises(&self, bytes: Vec<u8>) {
        self.writer.save(self.dir.join(PROMISES), bytes);
    }

    /// Whether the one-time step `name` was done in this folder (a marker
    /// beside the sessions, made by [`Store::mark_done`]; not a `.json`,
    /// so no session).
    pub fn done_once(&self, name: &str) -> bool {
        self.dir.join(name).exists()
    }

    /// Mark the one-time step `name` done, on the writer thread.
    pub fn mark_done(&self, name: &str) {
        self.writer.save(self.dir.join(name), Vec::new());
    }

    /// Wait until everything written so far is on disk.
    pub fn sync(&self) {
        self.writer.sync();
    }
}

/// The descriptions of the sessions in `dir`: `<id>.json` (`limits.json`
/// and `promises.json` beside them are no sessions).
fn metas(dir: &Path) -> impl Iterator<Item = Meta> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json") && p.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.parse::<u64>().is_ok()))
        .filter_map(|p| meta(&p))
}

/// When the file at `path` was last written (Unix ms).
fn written_at(path: &Path) -> Option<i64> {
    let at = fs::metadata(path).ok()?.modified().ok()?;
    Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
}

/// The session description at `path`; a file that is there and cannot be
/// read is logged.
fn meta(path: &Path) -> Option<Meta> {
    let text = fs::read_to_string(path).ok()?;
    let meta = serde_json::from_str::<Meta>(&text).ok();
    if meta.is_none() {
        tracing::warn!(path = %path.display(), "unreadable session description");
    }
    meta
}

/// A journal's entries as a reader wants them: its lines ([`read_lines`])
/// with the messages older versions tore made whole ([`stitch`]) and the
/// ones the CLI gave up taken back ([`nova_agent::dropped`]).
pub fn read(path: &Path) -> Vec<Entry> {
    let mut out = read_lines(path);
    stitch::mend(&mut out, None);
    nova_agent::dropped::take_back_all(&mut out);
    out
}

/// A journal's entries as its lines hold them, for [`Journal::merge`] (it
/// mends them itself, knowing which entry is still streaming). A line with
/// the same seq as the one before is a later copy of an entry that was
/// still streaming, and replaces it.
fn read_lines(path: &Path) -> Vec<Entry> {
    let Ok(file) = File::open(path) else { return Vec::new() };
    let mut reader = tail::Reader::default();
    for line in nova_child::read::lines(BufReader::new(file), nova_agent::wire::MAX_LINE) {
        if let nova_child::read::Line::Text(line) = line {
            reader.line(&line);
        }
    }
    reader.finish()
}

/// One more entry read after `out`: a later copy of the last one replaces it.
fn push_read(out: &mut Vec<Entry>, entry: Entry) {
    match out.last_mut() {
        Some(last) if last.seq == entry.seq => *last = entry,
        Some(last) if last.seq > entry.seq => {}
        _ => out.push(entry),
    }
}

/// The seq of a journal's last entry, read from the end of the file; of
/// what waited after it when the service stopped mid-text ([`tail`]).
fn last_seq(path: &Path) -> u64 {
    let Ok(mut file) = File::open(path) else { return 0 };
    let len = file.metadata().map_or(0, |m| m.len());
    let mut window = 64 * 1024;
    loop {
        let start = len.saturating_sub(window);
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(start)).and_then(|_| file.read_to_end(&mut bytes)).is_err() {
            return 0;
        }
        let text = String::from_utf8_lossy(&bytes);
        // The first line may be cut, unless the window starts the file.
        let whole = if start == 0 { &text[..] } else { text.split_once('\n').map_or("", |(_, rest)| rest) };
        match tail::last_seq(whole.lines().rev()) {
            Some((seq, sure)) if sure || start == 0 => return seq,
            None if start == 0 => return 0,
            _ => {}
        }
        window *= 4;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A fresh folder for a test.
    pub fn scratch() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("nova-agentd-test-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    impl Store {
        /// A store with a writer of its own.
        pub fn new_for_test(dir: PathBuf) -> Store {
            Store::new(dir, Writer::start().unwrap()).unwrap()
        }

        pub fn dir(&self) -> &Path {
            &self.dir
        }

        /// Session `id`'s journal as read from disk now.
        pub fn reload(&self, id: u64) -> Journal {
            self.sync();
            let mut journal = self.journal(id);
            journal.merge(read_lines(&journal.path()));
            journal
        }
    }

    #[test]
    fn the_last_seq_is_read_from_the_end_of_a_long_journal() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("1.jsonl");
        let line = |seq: u64, text: &str| format!("{{\"seq\":{seq},\"at\":0,\"item\":{{\"type\":\"user\",\"text\":\"{text}\"}}}}\n");
        let long = "y".repeat(200 * 1024);
        fs::write(&path, format!("{}{}{}{}{}", line(1, "a"), line(2, &long), line(3, &long), line(3, "a later copy"), "{\"seq\":4,\"at")).unwrap();
        assert_eq!(last_seq(&path), 3, "a torn last line is skipped");
        assert_eq!(read(&path).iter().map(|e| e.seq).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(last_seq(&dir.join("none.jsonl")), 0);
        let _ = fs::remove_dir_all(dir);
    }

    /// The service dies between the text's last copy and the entries that waited behind it: the file ends with
    /// a seq lower than the waiting line before it. Started again, the next entry does not take the waiting
    /// one's seq, and the user's words said mid-text are read back.
    #[test]
    fn a_crash_after_the_texts_last_copy_keeps_what_waited() {
        use nova_agent::{wire::Item, Event};
        let text = |delta: &str| Item::Agent { event: Event::Text { id: "m".into(), delta: delta.into() } };
        let store = Store::new_for_test(scratch());
        let mut j = store.journal(21);
        j.push(Item::user("go"), 1);
        j.push(text("Нач"), 2);
        // Said while the agent writes: held, on disk as a waiting line (seq 3).
        assert!(j.push(Item::user("а"), 3).is_empty());
        store.sync();
        // `flush` wrote the text's last copy (seq 2); the service is killed before the held entry is pushed.
        let path = store.journal_path(21);
        let last = serde_json::to_string(&Entry { seq: 2, at: 2, item: text("Начало") }).unwrap();
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        std::io::Write::write_all(&mut file, format!("{last}\n").as_bytes()).unwrap();
        drop(j);
        assert_eq!(last_seq(&path), 3, "the waiting line's, not the text's");
        let mut back = store.journal(21);
        let next = back.push(Item::user("дальше"), 4)[0].seq;
        store.sync();
        let items: Vec<(u64, Item)> = read(&path).into_iter().map(|e| (e.seq, e.item)).collect();
        assert_eq!(next, 4);
        assert_eq!(items.iter().map(|(seq, _)| *seq).collect::<Vec<_>>(), [1, 2, 3, 4]);
        assert_eq!((&items[2].1, &items[3].1), (&Item::user("а"), &Item::user("дальше")), "{items:?}");
        let _ = fs::remove_dir_all(store.dir());
    }
}
