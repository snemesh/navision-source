// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The one record of ducking in a session, shared by every `nova-voxd`
//! (the compositor's, the Помощник window's, a stand's) and outliving any
//! of them: what is lowered (`nova-voxd-duck.json`, the file `nova-sysd`
//! reads too) and who wants it lowered — a holder file per service that
//! speaks (`nova-voxd-duck.<id>.held`, its level inside), locked with
//! `flock` for as long as that service lives. The kernel lets go of a lock
//! when its process dies, even by SIGKILL, so a holder file nobody locks is
//! a dead service's: it is swept, and only then is what it lowered given
//! back. A live holder's speech is never cut by another service starting.
//!
//! Every change goes under one more lock (`nova-voxd-duck.lock`), so two
//! services never take each other's lowered volume for the original
//! (0.2 of 0.2, #1353) and steps of their fades never cross unseen.
//!
//! Prior art: PulseAudio's `module-role-ducking` and WirePlumber's role
//! policy keep ducking in one place, the sound server, which outlives the
//! programs that speak. NovaOS lowers from its own process (`docs/VOICE.md`
//! says why the role policy did not fit), so the record and its owners'
//! liveness take that place.

use super::lowered::Lowered;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, Write},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// Where a session's record is: the file of what is lowered, and its
/// lock and holder files beside it, named after it.
#[derive(Clone, Debug)]
pub struct Book {
    file: PathBuf,
}

impl Book {
    pub fn new(file: PathBuf) -> Self {
        Self { file }
    }

    fn dir(&self) -> &Path {
        self.file.parent().unwrap_or(Path::new("."))
    }

    fn stem(&self) -> String {
        self.file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
    }

    fn sibling(&self, suffix: &str) -> PathBuf {
        self.dir().join(format!("{}{suffix}", self.stem()))
    }

    /// The holder file of `id`.
    pub fn held_path(&self, id: &str) -> PathBuf {
        self.sibling(&format!(".{id}.held"))
    }

    /// Whether anything is recorded: lowered streams, or a holder (alive
    /// or one a dead service left).
    pub fn any(&self) -> bool {
        self.file.exists() || !self.holders().is_empty()
    }

    fn holders(&self) -> Vec<PathBuf> {
        let prefix = format!("{}.", self.stem());
        let Ok(entries) = std::fs::read_dir(self.dir()) else { return Vec::new() };
        entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".held")))
            .collect()
    }

    /// The record, locked until the [`Open`] is dropped. Waits for whoever
    /// holds it: they hold it only while they list or set the streams.
    pub fn open(&self) -> io::Result<Open<'_>> {
        let lock = OpenOptions::new().create(true).truncate(false).write(true).open(self.sibling(".lock"))?;
        flock(&lock, libc::LOCK_EX)?;
        let lowered = std::fs::read(&self.file).ok().and_then(|t| serde_json::from_slice(&t).ok()).unwrap_or_default();
        Ok(Open { book: self, _lock: lock, lowered })
    }
}

/// The record while locked.
pub struct Open<'a> {
    book: &'a Book,
    _lock: File,
    pub lowered: Lowered,
}

impl Open<'_> {
    /// What is lowered goes to the file, or the file goes when nothing is.
    /// Whole or not at all: `nova-sysd` reads it without the lock.
    pub fn save(&self) {
        let file = &self.book.file;
        if self.lowered.is_empty() {
            let _ = std::fs::remove_file(file);
        } else if let Ok(text) = serde_json::to_vec(&self.lowered) {
            if nova_paths::file::write_atomic(file, &text).is_err() {
                tracing::warn!(file = %file.display(), "duck: cannot keep what is lowered");
            }
        }
    }

    /// The levels the live services ask for; the holder files of dead ones
    /// are swept.
    pub fn levels(&self) -> Vec<f32> {
        let mut levels = Vec::new();
        for path in self.book.holders() {
            let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&path) else { continue };
            if flock(&file, libc::LOCK_EX | libc::LOCK_NB).is_ok() {
                // Nobody holds it: its service is gone.
                tracing::info!(holder = %path.display(), "duck: a service that lowered the others is gone");
                let _ = std::fs::remove_file(&path);
                continue;
            }
            let mut text = String::new();
            if file.read_to_string(&mut text).is_ok() {
                if let Ok(level) = text.trim().parse::<f32>() {
                    levels.push(level);
                }
            }
        }
        levels
    }

    /// Whether `id`'s holder file is still there (a service that ended
    /// removes its own).
    pub fn holds(&self, id: &str) -> bool {
        self.book.held_path(id).exists()
    }

    /// Removes `id`'s holder file.
    pub fn release(&self, id: &str) {
        let _ = std::fs::remove_file(self.book.held_path(id));
    }

    /// A holder file for `id`, locked by this process until the [`Held`] is
    /// dropped (or the process dies).
    pub fn hold(&self, id: &str) -> io::Result<Held> {
        let path = self.book.held_path(id);
        let file = OpenOptions::new().create(true).truncate(true).read(true).write(true).open(&path)?;
        flock(&file, libc::LOCK_EX | libc::LOCK_NB)?;
        Ok(Held { file })
    }
}

/// A service's own holder file, locked while it lives.
pub struct Held {
    file: File,
}

impl Held {
    /// The level asked for; none: nothing (it is not speaking).
    pub fn ask(&mut self, level: Option<f32>) {
        let text = level.map(|l| l.to_string()).unwrap_or_default();
        let wrote = self.file.set_len(0).and_then(|()| self.file.rewind()).and_then(|()| self.file.write_all(text.as_bytes()));
        if let Err(err) = wrote {
            tracing::warn!(%err, "duck: cannot write the level asked for");
        }
    }
}

/// A holder id never used before in this session: the pid, then a count
/// (one process may make more than one, as tests do).
pub fn fresh_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
}

/// `flock(2)`, retried when a signal cuts it.
pub fn flock(file: &File, how: libc::c_int) -> io::Result<()> {
    loop {
        // SAFETY: flock on a descriptor `file` owns for the call.
        if unsafe { libc::flock(file.as_raw_fd(), how) } == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.kind() != io::ErrorKind::Interrupted {
            return Err(err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(name: &str) -> Book {
        let dir = std::env::temp_dir().join(format!("nova-duck-ledger-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Book::new(dir.join("nova-voxd-duck.json"))
    }

    /// Sweeps until `id`'s holder file is gone, and says what levels the sweep found. A lock belongs to the open file,
    /// not to the descriptor: another test of this binary that starts a program forks, and its child holds a copy of
    /// every descriptor open then until it execs — the dropped holder's, and any this process opens to look at it
    /// (#1878). A dead service's children are gone or exec'd; here the lock goes a moment later, and the next sweep
    /// takes the file.
    fn swept(book: &Book, id: &str) -> Vec<f32> {
        // Each try waits for the lock itself (a blocking flock: the copies' children exec'd or gone); a try fails only
        // when another fork copied this very look meanwhile — a few at most.
        const TRIES: usize = 100;
        for _ in 0..TRIES {
            if let Ok(file) = File::open(book.held_path(id)) {
                let _ = flock(&file, libc::LOCK_EX);
            }
            let levels = book.open().unwrap().levels();
            if !book.held_path(id).exists() {
                return levels;
            }
        }
        panic!("{id} was not swept in {TRIES} tries");
    }

    /// The race of #1878 itself: a child forked while the holder lived holds
    /// its lock after the holder is dropped, until the child is gone.
    #[test]
    fn a_child_forked_while_a_holder_lived_holds_its_lock_until_it_is_gone() {
        let book = book("forked");
        let held = book.open().unwrap().hold("1-0").unwrap();
        // The child lives until the parent closes this pipe: not a time, which a loaded machine would overrun.
        let mut pipe = [0; 2];
        // SAFETY: a pipe into an array of two descriptors.
        assert_eq!(unsafe { libc::pipe(pipe.as_mut_ptr()) }, 0, "pipe");
        // SAFETY: the child only closes, reads and exits, touching nothing else of the parent's.
        let child = unsafe { libc::fork() };
        if child == 0 {
            unsafe {
                libc::close(pipe[1]);
                let mut byte = 0u8;
                libc::read(pipe[0], (&raw mut byte).cast(), 1);
                libc::_exit(0);
            }
        }
        assert!(child > 0, "fork");
        // SAFETY: the parent's own copy of the read end.
        unsafe { libc::close(pipe[0]) };
        drop(held);
        book.open().unwrap().levels();
        assert!(book.held_path("1-0").exists(), "the child holds it: not swept");
        // SAFETY: the write end, then the child forked above.
        unsafe { libc::close(pipe[1]) };
        let mut status = 0;
        unsafe { libc::waitpid(child, &mut status, 0) };
        assert!(swept(&book, "1-0").is_empty() && !book.any(), "swept once it is gone");
    }

    #[test]
    fn a_live_holder_is_counted_and_a_dead_ones_file_is_swept() {
        let book = book("holders");
        let mut held = book.open().unwrap().hold("1-0").unwrap();
        held.ask(Some(0.2));
        assert_eq!(book.open().unwrap().levels(), [0.2]);
        held.ask(None);
        assert!(book.open().unwrap().levels().is_empty(), "not speaking: no level");
        assert!(book.any());
        // Its process died: the lock is gone with it, the file stays.
        drop(held);
        assert!(swept(&book, "1-0").is_empty());
        assert!(!book.any(), "swept");
    }

    #[test]
    fn the_record_waits_for_whoever_holds_it() {
        let book = book("lock");
        let open = book.open().unwrap();
        let other = book.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let t = std::thread::spawn(move || {
            let _ = other.open().unwrap();
            tx.send(()).unwrap();
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(100)).is_err(), "locked");
        drop(open);
        rx.recv().unwrap();
        t.join().unwrap();
    }

    #[test]
    fn ids_are_never_the_same_twice() {
        assert_ne!(fresh_id(), fresh_id());
    }
}
