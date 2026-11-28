// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The machine's time zone changing (#1754): Settings, `timedatectl
//! set-timezone` or a trip put a new `/etc/localtime` (systemd-timedated
//! renames a new symlink over it). The wall clock does not move then, so
//! [`crate::clock`] hears nothing, yet «каждый день в 09:00» is 09:00 of
//! the new zone: the hub plans its deadlines anew as when the clock jumps.
//!
//! Kernel events only (`nova_watch`, which follows the file through the
//! rename): nothing wakes while nothing changes.

use nova_watch::{Target, Watch};
use std::{
    path::PathBuf,
    sync::mpsc,
    time::Duration,
};

/// The zone file the C library and jiff read when `TZ` is not set.
pub const LOCALTIME: &str = "/etc/localtime";

/// How long after a change the hub is told. The zone is read again only
/// when it has not been looked at for a second ([`nova_time::FRESH`]):
/// told at once, the hub could plan with the old zone it read a moment
/// before. One sleep per change of the zone, never while nothing
/// changes; a few more changes meanwhile are the same news.
const SETTLE: Duration = nova_time::FRESH.saturating_add(Duration::from_millis(100));

/// Call `tell` every time the zone file at `path` changes, until it
/// returns false. A watcher that cannot start is said in the log: a new
/// zone then applies from the next run or the next jump of the clock.
pub fn watch(path: PathBuf, tell: impl Fn() -> bool + Send + 'static) {
    watch_settled(path, SETTLE, tell)
}

fn watch_settled(path: PathBuf, settle: Duration, tell: impl Fn() -> bool + Send + 'static) {
    let (tx, rx) = mpsc::channel();
    let watcher = match nova_watch::Watcher::new(move |_| {
        let _ = tx.send(());
    }) {
        Ok(w) => w,
        Err(err) => return tracing::warn!(%err, "cannot watch the time zone: a new zone applies from the next run"),
    };
    watcher.watch(vec![Target::file(path)]);
    let spawned = std::thread::Builder::new().name("nova-agentd-zone".into()).spawn(move || {
        let _watcher = watcher;
        while rx.recv().is_ok() {
            std::thread::sleep(settle);
            // What came meanwhile is the same change.
            while rx.try_recv().is_ok() {}
            tracing::info!("the time zone changed");
            nova_time::reread();
            if !tell() {
                return;
            }
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "cannot watch the time zone");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_zone_put_as_timedated_puts_it_is_told() {
        let dir = std::env::temp_dir().join(format!("nova-agentd-zone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("localtime");
        std::os::unix::fs::symlink("/usr/share/zoneinfo/Europe/Moscow", &path).unwrap();
        let (told, heard) = mpsc::channel();
        watch_settled(path.clone(), Duration::ZERO, move || told.send(()).is_ok());
        // As timedated does: a new symlink renamed over the old one.
        let put = |zone: &str| {
            let tmp = dir.join(".#localtime");
            let _ = std::fs::remove_file(&tmp);
            std::os::unix::fs::symlink(zone, &tmp).unwrap();
            std::fs::rename(&tmp, &path).unwrap();
        };
        // The watch is set up on the watcher's thread: put until it is heard.
        let heard_once = (0..100).any(|_| {
            put("/usr/share/zoneinfo/Asia/Tokyo");
            heard.recv_timeout(Duration::from_millis(200)).is_ok()
        });
        assert!(heard_once, "the new zone was never told");
        while heard.recv_timeout(Duration::from_millis(300)).is_ok() {}
        // Another file beside it changes: nothing to tell.
        std::fs::write(dir.join("hostname"), "x").unwrap();
        assert!(heard.recv_timeout(Duration::from_millis(300)).is_err(), "only the zone is told");
        put("/usr/share/zoneinfo/Europe/Moscow");
        assert!(heard.recv_timeout(Duration::from_secs(5)).is_ok(), "the next change too");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
