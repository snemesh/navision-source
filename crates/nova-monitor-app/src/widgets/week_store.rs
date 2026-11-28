// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where «Нагрузка за неделю» keeps its hours between sessions:
//! `~/.local/state/nova/monitor-week.json`, read once at the start and
//! written whole on a worker thread when an hour began (at most once an
//! hour). A lost write loses nothing: the next reading spreads the load
//! since the saved mark over the hours between ([`nova_monitor::week`]).

use nova_monitor::week::Week;
use std::path::PathBuf;

pub fn path() -> PathBuf {
    nova_paths::xdg::state_home().join("nova").join("monitor-week.json")
}

/// The saved week; none saved or unreadable: an empty one.
pub fn load() -> Week {
    std::fs::read_to_string(path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// Write `week` down, off this thread.
pub fn save(week: &Week) {
    let (path, json) = (path(), serde_json::to_string(week).unwrap_or_default());
    let job = move || {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(err) = nova_paths::file::write_atomic(&path, json.as_bytes()) {
            tracing::warn!(%err, path = %path.display(), "widgets: cannot save the week");
        }
    };
    if let Err(err) = std::thread::Builder::new().name("widgets-week".into()).spawn(job) {
        tracing::warn!(%err, "widgets: no thread to save the week");
    }
}
