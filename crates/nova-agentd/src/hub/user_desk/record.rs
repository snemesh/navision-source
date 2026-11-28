// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What the service keeps of the user's desktop over a restart: the
//! user's consent and the record of lends and their ends
//! (`<state>/user-desk.json`, 0600). The leases themselves do not outlive
//! the service ([`nova_agent::user_desk::Event::Restarted`]). Written off
//! the actor, whole or not at all; a later write never loses to an
//! earlier one that was slower.

use nova_agent::user_desk::{Consent, LogEntry, LOG_KEPT};
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

/// The file's name beside the sessions.
pub const FILE: &str = "user-desk.json";

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(default)]
    pub consent: Consent,
    #[serde(default)]
    pub log: VecDeque<LogEntry>,
}

impl Kept {
    /// Add `entry`, the oldest going past [`LOG_KEPT`].
    pub fn note(&mut self, entry: LogEntry) {
        self.log.push_back(entry);
        while self.log.len() > LOG_KEPT {
            self.log.pop_front();
        }
    }
}

/// Where it is kept; `None` (tests): in memory only.
#[derive(Default)]
pub struct Disk {
    path: Option<PathBuf>,
    /// The number of the latest write asked, and the one written last.
    order: Arc<Mutex<(u64, u64)>>,
}

impl Disk {
    pub fn at(path: PathBuf) -> Disk {
        Disk { path: Some(path), order: Arc::default() }
    }

    /// What the file holds; nothing when it is not there or unreadable (said in the log).
    pub fn load(&self) -> Kept {
        let Some(path) = &self.path else { return Kept::default() };
        match std::fs::read(path) {
            Ok(bytes) => serde_json::from_slice::<Kept>(&bytes).unwrap_or_else(|err| {
                tracing::warn!(%err, path = %path.display(), "user desk: the record cannot be read, starting empty");
                Kept::default()
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Kept::default(),
            Err(err) => {
                tracing::warn!(%err, path = %path.display(), "user desk: the record cannot be read, starting empty");
                Kept::default()
            }
        }
    }

    /// Write `kept` on a thread of its own.
    pub fn save(&self, kept: &Kept) {
        let Some(path) = self.path.clone() else { return };
        let Ok(bytes) = serde_json::to_vec_pretty(kept) else { return };
        let order = self.order.clone();
        let n = {
            let mut o = order.lock().unwrap_or_else(|e| e.into_inner());
            o.0 += 1;
            o.0
        };
        if let Err(err) = nova_panic::spawn("nova-agentd-user-desk", move || write(&path, &bytes, n, &order)) {
            tracing::warn!(%err, "user desk: no thread to write the record, it is kept in memory");
        }
    }
}

/// Write `bytes` as write number `n`, unless a later one was written already.
fn write(path: &Path, bytes: &[u8], n: u64, order: &Mutex<(u64, u64)>) {
    let mut o = order.lock().unwrap_or_else(|e| e.into_inner());
    if o.1 > n {
        return;
    }
    if let Err(err) = nova_paths::file::write_private(path, bytes) {
        tracing::warn!(%err, path = %path.display(), "user desk: the record was not written");
        return;
    }
    o.1 = n;
}

#[cfg(test)]
mod tests {
    use super::*;
    use nova_agent::user_desk::Event;

    fn entry(at: i64) -> LogEntry {
        LogEntry { at, event: Event::Granted, task: 1, title: String::new(), by: 2, why: "w".into(), until: at + 1 }
    }

    #[test]
    fn the_record_is_bounded_and_kept_whole() {
        let mut kept = Kept::default();
        for at in 0..(LOG_KEPT as i64 + 25) {
            kept.note(entry(at));
        }
        assert_eq!(kept.log.len(), LOG_KEPT);
        assert_eq!(kept.log.front().map(|e| e.at), Some(25), "the oldest went first");
        let dir = std::env::temp_dir().join(format!("nova-user-desk-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let order = Mutex::new((2, 0));
        write(&path, &serde_json::to_vec(&kept).unwrap(), 2, &order);
        write(&path, b"{}", 1, &order);
        assert_eq!(Disk::at(path.clone()).load(), kept, "an earlier write that came late loses");
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        std::fs::write(&path, b"not json").unwrap();
        assert_eq!(Disk::at(path).load(), Kept::default());
        let _ = std::fs::remove_dir_all(dir);
    }
}
