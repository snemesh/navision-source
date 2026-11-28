// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The settings file new chats start from, as the window keeps it: read
//! once when the window opens, read again off the window's thread when it
//! changes (a worker that reads only the latest change: one not started yet
//! is dropped by the next), and kept as text, so a new chat never waits for
//! the disk.

use super::{launch::read_settings, BrainWindow};
use nova_app::{worker::{Order, Worker}, Waker};
use nova_brain::settings::new_chat;
use std::path::PathBuf;

pub(super) struct Settings {
    text: String,
    /// «Внешний вид» as the text says it ([`crate::ui::read`]).
    look: nova_settings::assistant_look::AssistantLook,
    /// Changes so far: each is one read, the latest one counts.
    changes: u64,
    /// Reads the file for a change. Only the latest change's read is taken
    /// in: an older one may have read the file before that change (#2519).
    reader: Worker<u64, (u64, String)>,
}

impl Settings {
    /// The file at `path`, read now (the window is not shown yet).
    pub(super) fn new(path: PathBuf, wake: Waker) -> Self {
        let text = read_settings(&path);
        nova_brain::settings::speak(&text);
        let reader = Worker::new("nova-brain-settings", Order::Latest, wake, move |change: u64| (change, read_settings(&path)));
        let look = crate::ui::read::look_in(&text);
        Self { text, look, changes: 0, reader }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    /// How the conversation reads, as «Внешний вид» chose.
    pub(super) fn look(&self) -> &nova_settings::assistant_look::AssistantLook {
        &self.look
    }

    /// The file changed: read it again, off this thread.
    fn changed(&mut self) {
        self.changes += 1;
        self.reader.push(self.changes);
    }

    /// Take in the latest read. True when the text changed.
    fn pump(&mut self) -> bool {
        let latest = self.changes;
        match self.reader.answers().into_iter().rfind(|(change, _)| *change == latest) {
            Some((_, text)) if text != self.text => {
                self.text = text;
                self.look = crate::ui::read::look_in(&self.text);
                true
            }
            _ => false,
        }
    }
}

impl BrainWindow {
    /// Settings changed: read them again; new chats start with the new
    /// choice once the read is in ([`Self::settings_read`]).
    pub(super) fn settings_change(&mut self) {
        self.settings.changed();
    }

    /// The settings read off the thread came in: the next new chat starts
    /// with them. True when they changed.
    pub(super) fn settings_read(&mut self) -> bool {
        if !self.settings.pump() {
            return false;
        }
        // The language chosen: what the window says from the next frame on.
        nova_brain::settings::speak(self.settings.text());
        self.app.composer.follow.read_settings(self.settings.text());
        // The agents' pages: hidden models and the user's own.
        self.app.menu.read_prefs(self.settings.text());
        let cwd = self.app.new_chat.cwd.clone();
        self.app.settings_chat(new_chat(self.settings.text(), cwd));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_read_off_the_thread_and_the_latest_counts() {
        let path = std::env::temp_dir().join(format!("nova-brain-settings-{}.json", std::process::id()));
        std::fs::write(&path, "one").unwrap();
        let wake = nova_app::prints::waker();
        let mut s = Settings::new(path.clone(), wake.clone());
        assert_eq!(s.text(), "one", "read when the window opens");
        std::fs::write(&path, "two").unwrap();
        s.changed();
        assert_eq!(s.text(), "one", "not read on this thread");
        // Read off the thread, a job of the window.
        nova_app::prints::rest(&wake);
        assert!(s.pump(), "the read comes in");
        assert_eq!(s.text(), "two");
        let _ = std::fs::remove_file(path);
    }

    /// The file changes several times before the reader answers (Settings
    /// saving a few choices in a row, each a change the window hears): the
    /// window ends up with the file as it is now, not as it was (#2519).
    #[test]
    fn the_latest_of_quick_changes_is_taken_in() {
        let path = std::env::temp_dir().join(format!("nova-brain-settings-quick-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"assistant":0}"#).unwrap();
        let wake = nova_app::prints::waker();
        let mut s = Settings::new(path.clone(), wake.clone());
        std::fs::write(&path, r#"{"assistant":1}"#).unwrap();
        for _ in 0..4 {
            s.changed();
        }
        nova_app::prints::rest(&wake);
        s.pump();
        let _ = std::fs::remove_file(&path);
        assert_eq!(s.text(), r#"{"assistant":1}"#, "the window keeps the settings of before the changes");
    }
}
