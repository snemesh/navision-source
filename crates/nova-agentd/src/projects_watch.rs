// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The watcher of `projects.json` (#1331): the user, a terminal or another
//! program may change the projects by hand while the service runs, and the
//! service's catalog, its dispatchers and the windows' groups follow then,
//! not only at the next start.
//!
//! Kernel events only (`nova_watch`, which follows the file through a
//! write-and-rename): nothing wakes while nothing changes. The hub reads the
//! file again in line with its own writes ([`crate::hub::Hub::on_projects_file`]);
//! a read of its own write finds what it has and changes nothing.

use crate::actor::Msg;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};

/// From now on `inbox` hears each change of the file at `path`. A watcher
/// that cannot start is said in the log: a change by hand then applies at
/// the service's next start or its next own write of the projects.
pub fn watch(path: PathBuf, inbox: Sender<Msg>) {
    use nova_watch::{Target, Watch};
    let (tx, rx) = mpsc::channel();
    let watcher = match nova_watch::Watcher::new(move |_| {
        let _ = tx.send(());
    }) {
        Ok(w) => w,
        Err(err) => return tracing::warn!(%err, "projects: cannot watch projects.json; a change by hand applies from the next start"),
    };
    watcher.watch(vec![Target::file(path)]);
    let spawned = std::thread::Builder::new().name("nova-agentd-projects".into()).spawn(move || {
        let _watcher = watcher;
        while rx.recv().is_ok() {
            // What came meanwhile is the same change: one read for all of it.
            while rx.try_recv().is_ok() {}
            if inbox.send(Msg::ProjectsFile).is_err() {
                return;
            }
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "projects: cannot start the watcher");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_change_by_hand_is_heard() {
        let dir = std::env::temp_dir().join(format!("nova-projects-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("projects.json");
        std::fs::write(&path, "{}").unwrap();
        let (inbox, heard) = mpsc::channel();
        watch(path.clone(), inbox);
        // The watch is set up on the watcher's thread: written until it is heard.
        let heard_once = (0..100).any(|_| {
            std::fs::write(&path, r#"{"projects":[]}"#).unwrap();
            heard.recv_timeout(Duration::from_millis(200)).is_ok()
        });
        assert!(heard_once, "never heard");
        while heard.recv_timeout(Duration::from_millis(300)).is_ok() {}
        std::fs::write(dir.join("settings.json"), "{}").unwrap();
        assert!(heard.recv_timeout(Duration::from_millis(300)).is_err(), "only projects.json");
        // As `jq … > tmp && mv tmp projects.json` does.
        std::fs::write(dir.join("tmp"), "{}").unwrap();
        std::fs::rename(dir.join("tmp"), &path).unwrap();
        assert!(matches!(heard.recv_timeout(Duration::from_secs(5)), Ok(Msg::ProjectsFile)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
