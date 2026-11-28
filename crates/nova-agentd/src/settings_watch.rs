// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The watcher of the compositor's `settings.json` for what the service
//! must act on at once, not only at an agent's next start: «Задачи в
//! Claude» ([`nova_agent::roles::RoleModels::remote_off`]), which keeps
//! published chats' CLIs running (`hub::remote_keep`).
//!
//! Kernel events only (`nova_watch`, which follows the file through the
//! compositor's write-and-rename): nothing wakes while nothing changes. The
//! file is read on this thread; the hub hears only a change of the switch.

use crate::actor::Msg;
use nova_agent::roles::RoleModels;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};

/// Whether the switch is on now; from then on `inbox` hears each change.
/// A watcher that cannot start is said in the log: the switch then applies
/// from the service's next start, nothing else stops.
pub fn watch(path: PathBuf, inbox: Sender<Msg>) -> bool {
    use nova_watch::{Target, Watch};
    // Watched before the first read: a change right after it is not missed.
    let (tx, rx) = mpsc::channel();
    let watcher = match nova_watch::Watcher::new(move |_| { let _ = tx.send(()); }) {
        Ok(w) => w,
        Err(err) => {
            tracing::warn!(%err, "settings: cannot watch settings.json; «Задачи на других устройствах» applies from the next start");
            return remote_on(&path);
        }
    };
    watcher.watch(vec![Target::file(path.clone())]);
    let on = remote_on(&path);
    let spawned = std::thread::Builder::new().name("nova-agentd-settings".into()).spawn(move || {
        let _watcher = watcher;
        let mut was = on;
        while rx.recv().is_ok() {
            // What came meanwhile is the same change: one read for all of it.
            while rx.try_recv().is_ok() {}
            let now = remote_on(&path);
            if now != was {
                was = now;
                if inbox.send(Msg::RemoteAccess(now)).is_err() {
                    return;
                }
            }
        }
    });
    if let Err(err) = spawned {
        tracing::warn!(%err, "settings: cannot start the watcher");
    }
    on
}

fn remote_on(path: &std::path::Path) -> bool {
    !RoleModels::read(path).remote_off
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn the_switch_is_heard_when_the_file_is_replaced() {
        let dir = std::env::temp_dir().join(format!("nova-settings-watch-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"role_models":{}}"#).unwrap();
        let (inbox, heard) = mpsc::channel();
        assert!(watch(path.clone(), inbox), "on by default");
        // Written as the compositor writes it: a new file renamed over the old.
        let put = |text: &str| {
            let tmp = dir.join("settings.json.tmp");
            std::fs::write(&tmp, text).unwrap();
            std::fs::rename(&tmp, &path).unwrap();
        };
        // The watch is set up on the watcher's thread: written until it is heard.
        let until = |text: &str| {
            for _ in 0..100 {
                put(text);
                if let Ok(msg) = heard.recv_timeout(Duration::from_millis(200)) {
                    return msg;
                }
            }
            panic!("never heard");
        };
        assert!(matches!(until(r#"{"theme":"dark","role_models":{"remote_off":true}}"#), Msg::RemoteAccess(false)));
        // Another setting changes: nothing to tell.
        put(r#"{"theme":"light","role_models":{"remote_off":true}}"#);
        assert!(heard.recv_timeout(Duration::from_millis(300)).is_err(), "only the switch is told");
        assert!(matches!(until(r#"{"theme":"light","role_models":{}}"#), Msg::RemoteAccess(true)));
        assert!(heard.recv_timeout(Duration::from_millis(300)).is_err(), "told once");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
