// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Folder watching for the window: when another program changes a shown
//! folder, it is read again. An adapter over `nova_watch` (kernel events,
//! gathered for a moment, followed through deletion and mounts): its
//! reports become `Res::Changed` and a wake of the window's loop.

use crate::io::{Res, Waker};
use nova_watch::{Event, Target, Watch};
use std::{path::PathBuf, sync::mpsc::Sender};

pub(crate) struct Watcher {
    /// None: the kernel gave no watcher (logged); folders are then read
    /// again only when the window asks.
    inner: Option<nova_watch::Watcher>,
}

impl Watcher {
    pub fn new(out: Sender<Res>, wake: Waker) -> Self {
        let inner = nova_watch::Watcher::new(move |events| {
            let dirs: Vec<PathBuf> = events
                .into_iter()
                .filter_map(|e| match e {
                    Event::Failed { path, error } => {
                        tracing::warn!(path = %path.display(), %error, "files: folder is not refreshed on outside changes");
                        None
                    }
                    // Whatever happened, the folder is read again and shows it.
                    e => Some(e.path().to_path_buf()),
                })
                .collect();
            if !dirs.is_empty() && out.send(Res::Changed { dirs }).is_ok() {
                wake();
            }
        });
        let inner = inner.map_err(|error| tracing::warn!(%error, "files: no folder watcher, folders are not refreshed on outside changes")).ok();
        Self { inner }
    }

    /// Watch exactly these folders from now on.
    pub fn watch(&self, dirs: Vec<PathBuf>) {
        if let Some(w) = &self.inner {
            w.watch(dirs.into_iter().map(Target::dir).collect());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        sync::{mpsc, Arc},
        time::{Duration, Instant},
    };

    #[test]
    fn a_shown_folder_deleted_and_made_again_is_read_again() {
        let d = std::env::temp_dir().join(format!("nova-files-watch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).expect("temp folder");
        let (tx, rx) = mpsc::channel();
        let w = Watcher::new(tx, Arc::new(|| {}));
        let inner = w.inner.as_ref().expect("inotify");
        w.watch(vec![d.clone()]);
        let until = Instant::now() + Duration::from_secs(30);
        while inner.applied() < 1 {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(5));
        }
        fs::remove_dir_all(&d).expect("rm");
        fs::create_dir(&d).expect("mkdir");
        fs::write(d.join("x"), "").expect("write");
        match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(Res::Changed { dirs }) => assert_eq!(dirs, std::slice::from_ref(&d)),
            _ => panic!("no change reported"),
        }
        let _ = fs::remove_dir_all(d);
    }
}
