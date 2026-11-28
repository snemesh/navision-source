// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The user's names for drives (`nova_disks::alias`), read and written off
//! the window's thread: loaded once at start on a thread of its own, and
//! each change written by a thread that ends with it; writes overtaken by a
//! newer one are skipped. The window under the fake server keeps its names
//! apart (`disks-fake.json`): the fake's serials are the real drives'.

use nova_disks::alias::{self, Aliases};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct Names {
    path: Option<PathBuf>,
    loaded: Receiver<Aliases>,
    /// The newest change sent to be written, and the newest written.
    sent: u64,
    written: Arc<Mutex<u64>>,
}

impl Names {
    /// Starts loading the names; `wake` wakes the window when they are in.
    pub fn start(wake: Wake) -> Names {
        let fake = std::env::var(nova_disks::FAKE_ENV).is_ok_and(|v| !v.is_empty() && v != "0");
        let path = if cfg!(test) { None } else { alias::path().map(|p| if fake { p.with_file_name("disks-fake.json") } else { p }) };
        Names::at(path, wake)
    }

    pub fn at(path: Option<PathBuf>, wake: Wake) -> Names {
        let (tx, loaded) = mpsc::channel();
        if let Some(p) = path.clone() {
            let w = wake.clone();
            let spawned = std::thread::Builder::new().name("nova-disks names".into()).spawn(move || {
                if tx.send(alias::load(&p)).is_ok() {
                    w();
                }
            });
            if let Err(err) = spawned {
                tracing::warn!(%err, "cannot load the drives' names");
            }
        }
        Names { path, loaded, sent: 0, written: Arc::default() }
    }

    /// The names loaded, once.
    pub fn pump(&mut self) -> Option<Aliases> {
        self.loaded.try_recv().ok()
    }

    /// Writes `aliases` on a thread of its own.
    pub fn save(&mut self, aliases: &Aliases) {
        let Some(path) = self.path.clone() else { return };
        self.sent += 1;
        let (gen, written, aliases) = (self.sent, self.written.clone(), aliases.clone());
        let spawned = std::thread::Builder::new().name("nova-disks names save".into()).spawn(move || {
            let mut last = written.lock().unwrap_or_else(|e| e.into_inner());
            if gen > *last {
                if let Err(err) = alias::save(&path, &aliases) {
                    tracing::warn!(%err, "cannot save the drives' names");
                }
                *last = gen;
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "cannot save the drives' names");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_disks::fake::server;
    use std::time::{Duration, Instant};

    #[test]
    fn names_are_saved_and_loaded_off_the_thread() {
        let dir = std::env::temp_dir().join(format!("nova-disks-names-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("disks.json");
        let mut n = Names::at(Some(path.clone()), Arc::new(|| {}));
        let s = server();
        let mut a = Aliases::default();
        let t0 = Instant::now();
        let first = loop {
            if let Some(a) = n.pump() {
                break a;
            }
            assert!(t0.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        };
        assert!(first.is_empty());
        a.set(&s.drives[1], "Архив");
        n.save(&a);
        a.set(&s.drives[1], "Склад");
        n.save(&a);
        let t0 = Instant::now();
        while alias::load(&path).display(&s.drives[1]) != "Склад" {
            assert!(t0.elapsed() < Duration::from_secs(5), "the newest name lands");
            std::thread::sleep(Duration::from_millis(2));
        }
        let mut again = Names::at(Some(path), Arc::new(|| {}));
        let t0 = Instant::now();
        let loaded = loop {
            if let Some(a) = again.pump() {
                break a;
            }
            assert!(t0.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2));
        };
        assert_eq!(loaded.display(&s.drives[1]), "Склад");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
