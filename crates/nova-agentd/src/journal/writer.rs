// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The thread that writes sessions to disk, so the hub never waits for it.
//!
//! Jobs run in the order they were sent, so a journal read after some
//! writes (a session's journal loaded again) sees all of them.
//!
//! A journal cut short by a crash may end in half a line. Before the first
//! line is appended to such a file, it gets the missing line break, so the
//! new line is not glued to the torn one and lost with it on reading. An
//! append the disk cut short is taken back (the file is cut to where it
//! was), and the file is looked at again before its next line, in case
//! even that failed.
//!
//! A write the disk refuses (no space left, a folder gone read-only) is
//! kept ([`super::owed`]) and given to the disk again before the next write
//! to that file, before a read of it, when another file the disk refused
//! takes a write again (space was freed), and as the service stops. Whoever
//! started the writer is told once when a file stops taking writes and once
//! when it took all that was owed to it ([`Trouble`]), so the user hears
//! that a chat is not kept before a restart loses it.

use super::owed::{How, Owed, Put};
use nova_agent::wire::Entry;
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::mpsc::{self, Sender},
    time::Duration,
};

/// How long [`Writer::sync`] waits for the disk at most: the service is
/// stopping, and systemd kills it if stopping takes too long.
const SYNC_WAIT: Duration = Duration::from_secs(10);

enum Job {
    /// Write to a file; its folder is made if needed.
    Put { path: PathBuf, put: Put },
    /// Read a journal and hand its entries over.
    Load { path: PathBuf, done: Box<dyn FnOnce(Vec<Entry>) + Send> },
    /// Run once every job sent before is done: a read of what was written.
    After(Box<dyn FnOnce() + Send>),
    /// Nothing owed to files under this path is written any more (erased).
    Forget(PathBuf),
    /// Say when every job sent before is done.
    Sync(Sender<()>),
}

/// Told on the writer thread when the file at a path stops taking writes
/// (the error) and when it took again all that was owed to it (`None`).
pub type Trouble = Box<dyn Fn(&Path, Option<&io::Error>) + Send>;

/// What the writer thread keeps between jobs.
struct Disk {
    /// Journals whose end was checked for a torn line: one per session.
    mended: HashSet<PathBuf>,
    /// Files whose last write failed: what they owe is in `owed`.
    failing: HashSet<PathBuf>,
    owed: Owed,
    /// Files refused are being tried again ([`Disk::written`]): not again within.
    retrying: bool,
    tell: Trouble,
}

/// The writer thread's queue; the thread ends when the last copy is dropped.
#[derive(Clone)]
pub struct Writer {
    tx: Sender<Job>,
}

impl Writer {
    /// A writer that only logs what the disk refuses.
    #[cfg(test)]
    pub fn start() -> io::Result<Writer> {
        Writer::start_telling(Box::new(|_, _| {}))
    }

    pub fn start_telling(tell: Trouble) -> io::Result<Writer> {
        let (tx, rx) = mpsc::channel::<Job>();
        std::thread::Builder::new().name("nova-agentd-disk".into()).spawn(move || {
            let mut disk = Disk { mended: HashSet::new(), failing: HashSet::new(), owed: Owed::default(), retrying: false, tell };
            for job in rx {
                disk.run(job);
            }
        })?;
        Ok(Writer { tx })
    }

    pub fn save(&self, path: PathBuf, bytes: Vec<u8>) {
        self.put(path, bytes, How::Save);
    }

    pub fn append(&self, path: PathBuf, text: String) {
        self.put(path, text.into_bytes(), How::Append);
    }

    /// Append `line` (ending in a line break) to a file of lines.
    pub fn append_line(&self, path: PathBuf, line: String) {
        self.put(path, line.into_bytes(), How::Line);
    }

    pub fn create(&self, path: PathBuf, text: String) {
        self.put(path, text.into_bytes(), How::Create);
    }

    /// Read the journal at `path` once the writes before are done; `done`
    /// gets its entries on the writer thread, the lines the disk still
    /// refuses with them.
    pub fn load(&self, path: PathBuf, done: impl FnOnce(Vec<Entry>) + Send + 'static) {
        self.send(Job::Load { path, done: Box::new(done) });
    }

    /// Run `then` on the writer thread once the writes before are done.
    pub fn after(&self, then: impl FnOnce() + Send + 'static) {
        self.send(Job::After(Box::new(then)));
    }

    /// Drop what is owed to the files under `path`: they are erased, a
    /// late write must not make them again.
    pub fn forget(&self, path: PathBuf) {
        self.send(Job::Forget(path));
    }

    /// Wait until everything sent so far is on disk (the service stops).
    pub fn sync(&self) {
        let (tx, rx) = mpsc::channel();
        self.send(Job::Sync(tx));
        if rx.recv_timeout(SYNC_WAIT).is_err() {
            tracing::warn!(secs = SYNC_WAIT.as_secs(), "the disk did not take the last journal lines in time: they may be lost");
        }
    }

    fn put(&self, path: PathBuf, bytes: Vec<u8>, how: How) {
        self.send(Job::Put { path, put: Put { bytes, how } });
    }

    fn send(&self, job: Job) {
        if self.tx.send(job).is_err() {
            tracing::warn!("the disk writer is gone");
        }
    }
}

impl Disk {
    fn run(&mut self, job: Job) {
        match job {
            Job::Put { path, put } => self.put(&path, put),
            Job::Load { path, done } => {
                self.retry(&path);
                let mut entries = super::read_lines(&path);
                let owed = self.owed.lines(&path).filter_map(|l| serde_json::from_slice::<Entry>(l).ok());
                owed.for_each(|entry| super::push_read(&mut entries, entry));
                done(entries);
            }
            Job::After(then) => then(),
            Job::Forget(under) => {
                self.owed.forget_under(&under);
                self.mended.retain(|p| !p.starts_with(&under));
                // Nothing of it is refused any more: whoever was told hears so.
                let gone: Vec<PathBuf> = self.failing.iter().filter(|p| p.starts_with(&under)).cloned().collect();
                for path in gone {
                    self.failing.remove(&path);
                    (self.tell)(&path, None);
                }
            }
            Job::Sync(tx) => {
                for path in self.owed.paths() {
                    self.retry(&path);
                }
                let (bytes, writes) = self.owed.size();
                if writes > 0 {
                    tracing::warn!(writes, bytes, files = self.failing.len(), "the disk still refuses: what it owes is lost if the service stops");
                }
                let _ = tx.send(());
            }
        }
    }

    /// Write `put` to `path`, after what is owed to it.
    fn put(&mut self, path: &Path, put: Put) {
        self.owed.moot(path, put.how);
        let result = self.settle(path).and_then(|()| self.write(path, &put.bytes, put.how));
        match result {
            Ok(()) => self.written(path),
            Err(err) => {
                if !self.owed.keep(path, put) {
                    tracing::warn!(path = %path.display(), "the disk refuses and too much is owed already: a write is dropped");
                }
                self.refused(path, &err);
            }
        }
    }

    /// Give `path` what is owed to it, if anything.
    fn retry(&mut self, path: &Path) {
        if !self.owed.has(path) {
            return;
        }
        match self.settle(path) {
            Ok(()) => self.written(path),
            Err(err) => self.refused(path, &err),
        }
    }

    /// Write what is owed to `path`, in order, up to the first refusal.
    fn settle(&mut self, path: &Path) -> io::Result<()> {
        let mut owed = self.owed.take(path).into_iter();
        while let Some(put) = owed.next() {
            if let Err(err) = self.write(path, &put.bytes, put.how) {
                self.owed.put_back(path, std::iter::once(put).chain(owed).collect());
                return Err(err);
            }
        }
        Ok(())
    }

    /// `path` took a write and owes nothing: told once if it had refused,
    /// and the other files refused are tried again (space was freed).
    fn written(&mut self, path: &Path) {
        if !self.failing.remove(path) {
            return;
        }
        let dropped = self.owed.dropped(path);
        tracing::info!(path = %path.display(), dropped, "written again");
        (self.tell)(path, None);
        // Once, not within a retry: each file refused is tried once per file written again.
        if self.retrying {
            return;
        }
        self.retrying = true;
        for other in self.owed.paths() {
            self.retry(&other);
        }
        self.retrying = false;
    }

    fn refused(&mut self, path: &Path, err: &io::Error) {
        tracing::warn!(%err, path = %path.display(), "cannot write");
        if self.failing.insert(path.to_path_buf()) {
            (self.tell)(path, Some(err));
        }
    }

    fn write(&mut self, path: &Path, bytes: &[u8], how: How) -> io::Result<()> {
        match how {
            How::Save => nova_paths::file::write_private(path, bytes),
            How::Line if !self.mended.contains(path) => {
                let torn = torn(path)?;
                let mended: Vec<u8> = if torn { [b"\n", bytes].concat() } else { bytes.to_vec() };
                write(path, &mended, how)?;
                self.mended.insert(path.to_path_buf());
                Ok(())
            }
            _ => write(path, bytes, how).inspect_err(|_| {
                // What the disk cut short may still be there: looked at before the next line.
                self.mended.remove(path);
            }),
        }
    }
}

/// Whether the file at `path` ends in half a line (no file: no).
fn torn(path: &Path) -> io::Result<bool> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    if file.metadata()?.len() == 0 {
        return Ok(false);
    }
    let mut last = [0u8];
    file.seek(SeekFrom::End(-1))?;
    file.read_exact(&mut last)?;
    Ok(last[0] != b'\n')
}

/// Write `bytes` to `path` (not a [`How::Save`]); an append cut short is
/// taken back to where the file ended, so a retry does not repeat it.
fn write(path: &Path, bytes: &[u8], how: How) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    }
    let append = how != How::Create;
    let mut file = OpenOptions::new().create(true).write(true).append(append).truncate(!append).mode(0o600).open(path)?;
    let before = if append { file.metadata()?.len() } else { 0 };
    file.write_all(bytes).inspect_err(|_| {
        if append {
            let _ = file.set_len(before);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::tests::scratch;

    fn line(seq: u64, text: &str) -> String {
        format!("{{\"seq\":{seq},\"at\":0,\"item\":{{\"type\":\"user\",\"text\":\"{text}\"}}}}\n")
    }

    #[test]
    fn jobs_run_in_order_and_a_load_sees_the_writes_before_it() {
        let dir = scratch();
        let w = Writer::start().unwrap();
        let path = dir.join("deep/1.jsonl");
        w.create(path.clone(), line(1, "a"));
        w.append_line(path.clone(), line(2, "b"));
        let (tx, rx) = mpsc::channel();
        w.load(path.clone(), move |entries| tx.send(entries.len()).unwrap());
        assert_eq!(rx.recv_timeout(SYNC_WAIT).unwrap(), 2);
        w.save(dir.join("1.json"), b"{}".to_vec());
        w.sync();
        assert_eq!(fs::read(dir.join("1.json")).unwrap(), b"{}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_that_stops_taking_writes_is_told_once_and_once_when_it_takes_them_again() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        // A file where the journal's folder should be: nothing can be written under it.
        fs::write(dir.join("in-the-way"), "").unwrap();
        let path = dir.join("in-the-way/1.jsonl");
        let (tx, rx) = mpsc::channel();
        let w = Writer::start_telling(Box::new(move |path, err| tx.send((path.to_path_buf(), err.is_some())).unwrap())).unwrap();
        w.append_line(path.clone(), line(1, "a"));
        w.append_line(path.clone(), line(2, "b"));
        w.sync();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [(path.clone(), true)], "two writes refused, told once");
        fs::remove_file(dir.join("in-the-way")).unwrap();
        w.append_line(path.clone(), line(3, "c"));
        w.append_line(path.clone(), line(4, "d"));
        w.sync();
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [(path, false)], "and once that it is written again");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_line_after_a_torn_one_is_not_lost() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("1.jsonl");
        fs::write(&path, format!("{}{{\"seq\":2,\"at", line(1, "a"))).unwrap();
        let w = Writer::start().unwrap();
        w.append_line(path.clone(), line(2, "b"));
        w.append_line(path.clone(), line(3, "c"));
        w.sync();
        let seqs: Vec<u64> = crate::journal::read(&path).iter().map(|e| e.seq).collect();
        assert_eq!(seqs, [1, 2, 3]);
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 4, "one break mended, none added after");
        let _ = fs::remove_dir_all(dir);
    }

    fn seqs(path: &Path) -> Vec<u64> {
        crate::journal::read(path).iter().map(|e| e.seq).collect()
    }

    /// #1128: what the disk refused is written once it takes writes again,
    /// in order, and a read meanwhile has it.
    #[test]
    fn refused_lines_are_kept_read_back_and_written_once_the_disk_takes_them() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("in-the-way"), "").unwrap();
        let path = dir.join("in-the-way/1.jsonl");
        let (tx, rx) = mpsc::channel();
        let w = Writer::start_telling(Box::new(move |_, err| tx.send(err.is_some()).unwrap())).unwrap();
        w.append_line(path.clone(), line(1, "a"));
        w.append_line(path.clone(), line(2, "b"));
        let (got, read) = mpsc::channel();
        w.load(path.clone(), move |entries| got.send(entries.iter().map(|e| e.seq).collect::<Vec<_>>()).unwrap());
        assert_eq!(read.recv_timeout(SYNC_WAIT).unwrap(), [1, 2], "a journal read back has what the disk owes");
        fs::remove_file(dir.join("in-the-way")).unwrap();
        w.append_line(path.clone(), line(3, "c"));
        w.sync();
        assert_eq!(seqs(&path), [1, 2, 3], "nothing refused is lost, and the order is kept");
        assert_eq!(rx.try_iter().collect::<Vec<_>>(), [true, false]);
        let _ = fs::remove_dir_all(dir);
    }

    /// A disk that is well again for one file takes what another owes;
    /// the service stopping tries once more too.
    #[test]
    fn a_file_written_again_lets_the_others_try_and_a_sync_tries_all() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a"), "").unwrap();
        fs::write(dir.join("b"), "").unwrap();
        let (a, b) = (dir.join("a/1.jsonl"), dir.join("b/2.jsonl"));
        let w = Writer::start().unwrap();
        w.append_line(a.clone(), line(1, "a"));
        w.append_line(b.clone(), line(1, "b"));
        w.sync();
        fs::remove_file(dir.join("a")).unwrap();
        fs::remove_file(dir.join("b")).unwrap();
        w.append_line(a.clone(), line(2, "a"));
        w.sync();
        assert_eq!((seqs(&a), seqs(&b)), (vec![1, 2], vec![1]), "space freed for one is freed for all");
        let _ = fs::remove_dir_all(dir);
    }

    /// An erased session's refused writes do not make its files again.
    #[test]
    fn what_an_erased_file_owed_is_forgotten() {
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("x"), "").unwrap();
        let path = dir.join("x/1.jsonl");
        let w = Writer::start().unwrap();
        w.append_line(path.clone(), line(1, "a"));
        w.forget(dir.join("x"));
        w.sync();
        fs::remove_file(dir.join("x")).unwrap();
        w.sync();
        assert!(!path.exists());
        let _ = fs::remove_dir_all(dir);
    }

    /// A line whose write failed may leave half of it behind: the next one
    /// is not glued to it, though the file was mended before.
    #[test]
    fn a_line_after_a_failed_write_is_not_glued_to_what_it_left() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch();
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("1.jsonl");
        let w = Writer::start().unwrap();
        w.append_line(path.clone(), line(1, "a"));
        w.sync();
        // The disk cut a line short and refused the rest.
        fs::write(&path, format!("{}{{\"seq\":2,\"at", line(1, "a"))).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o400)).unwrap();
        if OpenOptions::new().append(true).open(&path).is_ok() {
            // Root writes to anything: the refusal cannot be made here.
            let _ = fs::remove_dir_all(dir);
            return;
        }
        w.append_line(path.clone(), line(2, "b"));
        w.sync();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        w.append_line(path.clone(), line(3, "c"));
        w.sync();
        assert_eq!(seqs(&path), [1, 2, 3]);
        let _ = fs::remove_dir_all(dir);
    }

}
