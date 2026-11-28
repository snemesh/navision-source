// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Where the cloud sessions started here are kept between windows: one
//! file of the Помощник's state, `$XDG_STATE_HOME/nova/brain-cloud.json`,
//! read once as the window opens and written whole, off the window's
//! thread, when a session is started, told more or let go. The CLI does
//! not list cloud sessions (`claude agents` lists this computer's), so
//! this list is the Помощник's own.
//!
//! Bounded: the newest [`MOST_TASKS`] sessions, each with its last
//! [`MOST_SAID`] messages of at most [`MOST_TEXT`] chars.

use super::{Sent, Task};
use std::path::PathBuf;

/// As many as the sidebar's «Облако» shows with room to spare: an older
/// one is still on claude.ai, in its own list of sessions.
pub const MOST_TASKS: usize = 50;
/// What the page lists of what was said from here.
pub const MOST_SAID: usize = 40;
/// A message as kept: the page shows its start, claude.ai the whole.
pub const MOST_TEXT: usize = 4000;

/// The file, or nothing (tests, a window that keeps nothing).
#[derive(Debug, Clone, Default)]
pub struct Store {
    path: Option<PathBuf>,
}

impl Store {
    pub fn of_user() -> Self {
        Self::at(nova_paths::xdg::state_home().join("nova/brain-cloud.json"))
    }

    pub fn at(path: PathBuf) -> Self {
        Self { path: Some(path) }
    }

    /// What was kept, the newest first; nothing when there is no file or
    /// it cannot be read (said in the log).
    pub fn load(&self) -> Vec<Task> {
        let Some(path) = &self.path else { return Vec::new() };
        let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
        match serde_json::from_slice::<Vec<Task>>(&bytes) {
            Ok(mut tasks) => {
                bound(&mut tasks);
                tasks
            }
            Err(err) => {
                tracing::warn!(%err, path = %path.display(), "the cloud sessions cannot be read");
                Vec::new()
            }
        }
    }

    /// Keep `tasks` (on a thread of its own: the window does not wait).
    pub fn save(&self, tasks: &[Task]) {
        let Some(path) = self.path.clone() else { return };
        let mut kept = tasks.to_vec();
        bound(&mut kept);
        let bytes = serde_json::to_vec_pretty(&kept).unwrap_or_default();
        let spawned = std::thread::Builder::new().name("nova-brain-cloud".into()).spawn(move || {
            if let Err(err) = nova_paths::file::write_atomic(&path, &bytes) {
                tracing::warn!(%err, path = %path.display(), "the cloud sessions are not kept");
            }
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "no thread to keep the cloud sessions");
        }
    }
}

/// What was being sent when the file was written is not known to have gone.
/// The bounds of the module's comment.
pub(super) fn bound(tasks: &mut Vec<Task>) {
    tasks.truncate(MOST_TASKS);
    for t in tasks {
        // A session still starting goes on in its tab: its task waits for the link.
        let skip = usize::from(t.session.is_none());
        for s in t.said.iter_mut().skip(skip).filter(|s| s.sent == Sent::Sending) {
            s.sent = Sent::Failed(crate::words::cloud::unknown().into());
        }
        let extra = t.said.len().saturating_sub(MOST_SAID);
        t.said.drain(..extra);
        for s in &mut t.said {
            if let Some((cut, _)) = s.text.char_indices().nth(MOST_TEXT) {
                s.text.truncate(cut);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cloud::Said;

    fn task(key: u64, said: usize) -> Task {
        let said = (0..said).map(|i| Said { text: format!("m{i}"), at: i as i64, sent: Sent::Sent }).collect();
        Task { key, session: Some(format!("session_{key}")), title: "t".into(), folder: "/p".into(), started: 1, said }
    }

    #[test]
    fn what_is_kept_comes_back_bounded() {
        let dir = std::env::temp_dir().join(format!("nova-brain-cloud-{}", std::process::id()));
        let store = Store::at(dir.join("cloud.json"));
        assert!(store.load().is_empty(), "no file: nothing");
        let mut tasks: Vec<Task> = (0..MOST_TASKS as u64 + 3).map(|k| task(k, 2)).collect();
        tasks[0] = task(0, MOST_SAID + 5);
        tasks[0].said[MOST_SAID + 4].text = "я".repeat(MOST_TEXT + 10);
        let bytes = serde_json::to_vec(&tasks).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cloud.json"), bytes).unwrap();
        let back = store.load();
        assert_eq!(back.len(), MOST_TASKS);
        assert_eq!(back[0].said.len(), MOST_SAID, "the last ones");
        assert_eq!(back[0].said[0].text, "m5");
        assert_eq!(back[0].said[MOST_SAID - 1].text.chars().count(), MOST_TEXT);
        std::fs::write(dir.join("cloud.json"), b"oops").unwrap();
        assert!(store.load().is_empty(), "unreadable: nothing");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
