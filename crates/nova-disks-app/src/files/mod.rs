// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Questions about files answered off the window's thread: what is at a
//! path (there or not, its size, room for it) and which file the user
//! picks in the desktop's chooser (`chooser`). Each question runs on a
//! thread of its own that ends with its answer and wakes the window.

mod chooser;

pub use chooser::Pick;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

/// What is at a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FileInfo {
    pub exists: bool,
    pub is_file: bool,
    pub size: u64,
    /// Its folder is there, or can be made (only the last folder is).
    pub room_for_dir: bool,
    /// Free space for everybody on the filesystem it would go on.
    pub free: Option<u64>,
}

/// An answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    Checked(PathBuf, FileInfo),
    /// The file picked; `None` when the chooser was closed.
    Picked(Option<String>),
    /// No chooser to ask (no portal on the session bus): why.
    NoChooser(String),
    /// /etc/fstab and /etc/crypttab, as far as labels go.
    Tabs(nova_disks::tabs::Tabs),
}

/// Looks at `path`; may block on a slow mount.
pub fn probe(path: &Path) -> FileInfo {
    let meta = std::fs::metadata(path).ok();
    let dir = path.parent().unwrap_or(Path::new("/"));
    let room_for_dir = dir.is_dir() || dir.parent().is_some_and(Path::is_dir);
    let there = path.ancestors().skip(1).find(|a| a.is_dir());
    FileInfo {
        exists: meta.is_some(),
        is_file: meta.as_ref().is_some_and(|m| m.is_file()),
        size: meta.map_or(0, |m| m.len()),
        room_for_dir,
        free: there.and_then(nova_disks::image::free_space),
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// The questions in flight and their answers.
pub struct Files {
    tx: Sender<Answer>,
    rx: Receiver<Answer>,
    wake: Wake,
    /// The chooser is open: one at a time.
    picking: bool,
}

impl Files {
    /// `wake` wakes the window's loop when an answer is in.
    pub fn new(wake: Wake) -> Files {
        let (tx, rx) = mpsc::channel();
        Files { tx, rx, wake, picking: false }
    }

    fn spawn(&self, name: &str, work: impl FnOnce() -> Answer + Send + 'static) {
        let (tx, wake) = (self.tx.clone(), self.wake.clone());
        let spawned = std::thread::Builder::new().name(name.into()).spawn(move || {
            if tx.send(work()).is_ok() {
                wake();
            }
        });
        if let Err(err) = spawned {
            let _ = self.tx.send(Answer::NoChooser(err.to_string()));
        }
    }

    /// Looks at `path`.
    pub fn check(&self, path: PathBuf) {
        self.spawn("nova-disks probe", move || {
            let info = probe(&path);
            Answer::Checked(path, info)
        });
    }

    /// Reads /etc/fstab and /etc/crypttab.
    pub fn tabs(&self) {
        self.spawn("nova-disks tabs", || Answer::Tabs(nova_disks::tabs::Tabs::read()));
    }

    /// Opens the chooser, unless it is open already.
    pub fn pick(&mut self, how: Pick) {
        if self.picking {
            return;
        }
        self.picking = true;
        self.spawn("nova-disks chooser", move || match chooser::choose(&how) {
            Ok(file) => Answer::Picked(file),
            Err(why) => Answer::NoChooser(why),
        });
    }

    /// The answers in since last asked.
    pub fn take(&mut self) -> Vec<Answer> {
        let answers: Vec<Answer> = self.rx.try_iter().collect();
        if answers.iter().any(|a| matches!(a, Answer::Picked(_) | Answer::NoChooser(_))) {
            self.picking = false;
        }
        answers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Duration, Instant};

    #[test]
    fn probes_say_what_is_there() {
        let dir = std::env::temp_dir().join(format!("nova-disks-app-probe-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.img");
        std::fs::write(&f, b"12345").unwrap();
        let i = probe(&f);
        assert!(i.exists && i.is_file && i.size == 5 && i.room_for_dir && i.free.is_some());
        let d = probe(&dir);
        assert!(d.exists && !d.is_file);
        let new = probe(&dir.join("Образы").join("x.img"));
        assert!(!new.exists && new.room_for_dir, "the last folder can be made");
        assert!(!probe(&dir.join("a").join("b").join("x.img")).room_for_dir, "a whole tree cannot");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn answers_come_back_and_wake() {
        let woke = Arc::new(AtomicUsize::new(0));
        let w = woke.clone();
        let mut files = Files::new(Arc::new(move || {
            w.fetch_add(1, Ordering::Relaxed);
        }));
        files.check(PathBuf::from("/"));
        let t0 = Instant::now();
        let answers = loop {
            let a = files.take();
            if !a.is_empty() || t0.elapsed() > Duration::from_secs(2) {
                break a;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(matches!(&answers[..], [Answer::Checked(p, i)] if p == Path::new("/") && i.exists && !i.is_file));
        assert_eq!(woke.load(Ordering::Relaxed), 1);
    }
}
