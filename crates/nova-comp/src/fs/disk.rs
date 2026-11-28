// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Small state files (settings, terminal desktops) written off the main
//! thread: one writer thread, started with the first write, sleeps until
//! there is something to write, keeps only the latest content of each file
//! and replaces it whole (a temporary file renamed over it), so a crash
//! never leaves half a file. [`flush`] waits for what is queued before
//! NovaOS exits.

use std::{
    path::PathBuf,
    sync::{
        mpsc::{self, Receiver, Sender},
        Mutex, OnceLock,
    },
    time::Duration,
};

/// How long [`flush`] waits for the disk at exit.
const FLUSH_WAIT: Duration = Duration::from_secs(2);

enum Job {
    /// Write `bytes` to `path`; `what` names the file in a warning.
    Write { path: PathBuf, bytes: Vec<u8>, what: &'static str },
    /// Everything before this is written: say so.
    Flush(Sender<()>),
}

fn writer() -> Option<&'static Mutex<Sender<Job>>> {
    static WRITER: OnceLock<Option<Mutex<Sender<Job>>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let (jobs, queue) = mpsc::channel();
            match nova_panic::spawn("nova-disk", move || run(queue)) {
                Ok(_) => Some(Mutex::new(jobs)),
                Err(err) => {
                    tracing::warn!(%err, "no disk writer: state files are written on the main thread");
                    None
                }
            }
        })
        .as_ref()
}

/// From now on only files under `root` are written, none at all without
/// one: a nested desk reads the user's files but keeps its changes in a
/// copy of its own ([`crate::agent::desk::home`]), so the user's stay as
/// they are.
pub fn confine(root: Option<PathBuf>) {
    if ONLY_IN.set(root).is_err() {
        tracing::warn!("the files' folder was confined already");
    }
}

/// The only folder written in, once [`confine`]d (`None` inside: none).
static ONLY_IN: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Whether `path` may be written now.
fn allowed(path: &std::path::Path) -> bool {
    ONLY_IN.get().is_none_or(|root| inside(root.as_deref(), path))
}

/// Whether `path` is in `root` (nowhere without one).
fn inside(root: Option<&std::path::Path>, path: &std::path::Path) -> bool {
    root.is_some_and(|root| path.starts_with(root))
}

/// Replace the file at `path` with `bytes`, soon and off this thread.
pub fn write(path: PathBuf, bytes: Vec<u8>, what: &'static str) {
    if !allowed(&path) {
        tracing::debug!(path = %path.display(), what, "a nested desk's: not written");
        return;
    }
    let job = Job::Write { path, bytes, what };
    let rejected = match writer() {
        Some(jobs) => jobs.lock().unwrap_or_else(|e| e.into_inner()).send(job).err().map(|e| e.0),
        None => Some(job),
    };
    if let Some(Job::Write { path, bytes, what }) = rejected {
        replace(&path, &bytes, what);
    }
}

/// Replace the file at `path` with `bytes` on this thread, before it
/// returns (NovaOS is ending): after what is queued, so that an older
/// content of the same file still waiting for the writer does not land
/// over this one. An error is the caller's to tell.
pub fn write_now(path: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
    flush();
    nova_paths::file::write_atomic(path, bytes)
}

/// Wait (a little) until every queued write is on disk.
pub fn flush() {
    let Some(jobs) = writer() else { return };
    let (done, written) = mpsc::channel();
    if jobs.lock().unwrap_or_else(|e| e.into_inner()).send(Job::Flush(done)).is_ok() && written.recv_timeout(FLUSH_WAIT).is_err() {
        tracing::warn!("state files not written before exit");
    }
}

fn run(queue: Receiver<Job>) {
    while let Ok(first) = queue.recv() {
        // What piled up meanwhile: only the latest content of each file.
        let mut batch: Vec<(PathBuf, Vec<u8>, &'static str)> = Vec::new();
        let mut flushed = Vec::new();
        for job in std::iter::once(first).chain(queue.try_iter()) {
            match job {
                Job::Write { path, bytes, what } => {
                    batch.retain(|(p, _, _)| *p != path);
                    batch.push((path, bytes, what));
                }
                Job::Flush(done) => flushed.push(done),
            }
        }
        for (path, bytes, what) in batch {
            replace(&path, &bytes, what);
        }
        for done in flushed {
            let _ = done.send(());
        }
    }
}

/// Write the whole file next to `path` and rename it over it.
fn replace(path: &std::path::Path, bytes: &[u8], what: &str) {
    if let Err(err) = nova_paths::file::write_atomic(path, bytes) {
        tracing::warn!(%err, path = %path.display(), "cannot save {what}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_confined_desk_writes_only_in_its_own_folder() {
        let root = std::path::Path::new("/run/user/1000/nova/desk-stand-fix.7");
        assert!(inside(Some(root), &root.join("settings.json")));
        assert!(inside(Some(root), &root.join("state/nova/layout.json")));
        assert!(!inside(Some(root), std::path::Path::new("/home/u/.config/nova/settings.json")), "#1181: the user's file stays theirs");
        assert!(!inside(Some(root), std::path::Path::new("/run/user/1000/nova/desk-stand-fix.70/x")), "a folder beside it is not it");
        assert!(!inside(None, std::path::Path::new("/run/user/1000/nova/desk-stand-fix.7/settings.json")), "a desk without its copies writes nothing");
    }

    #[test]
    fn writes_land_whole_and_the_latest_wins() {
        let dir = std::env::temp_dir().join(format!("nova-disk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("deep").join("settings.json");
        for n in 0..50 {
            write(file.clone(), format!("{{\"n\":{n}}}").into_bytes(), "test settings");
        }
        flush();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "{\"n\":49}");
        assert!(!dir.join("deep").join("settings.json.tmp").exists(), "no temporary file is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn interleaved_files_each_keep_their_latest() {
        let dir = std::env::temp_dir().join(format!("nova-disk-two-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (a, b) = (dir.join("settings.json"), dir.join("desks.json"));
        for n in 0..50 {
            write(a.clone(), format!("{{\"dock\":{n}}}").into_bytes(), "test settings");
            write(b.clone(), format!("{{\"desk\":{}}}", 100 + n).into_bytes(), "test desks");
        }
        flush();
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "{\"dock\":49}");
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "{\"desk\":149}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_write_at_exit_is_not_undone_by_an_older_one_still_queued() {
        let dir = std::env::temp_dir().join(format!("nova-disk-now-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("layout.json");
        // The writer is busy with a big file while the older content waits.
        write(dir.join("big"), vec![b'x'; 64 << 20], "test big");
        write(file.clone(), b"older".to_vec(), "test layout");
        write_now(&file, b"newer").unwrap();
        flush();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "newer", "the last content written is the file's");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
