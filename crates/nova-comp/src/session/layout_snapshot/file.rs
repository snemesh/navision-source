// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! The snapshot as it is kept: `$XDG_STATE_HOME/nova/layout.json` — the
//! desktop each monitor shows (by connector name) and every window's place
//! (by [`Key`]): monitor, desktop, frame, state. Kept on disk, not in the
//! runtime folder: terminals and Claude come back after a new login too.
//! Windows known by their process are of one boot only (the file names the
//! boot, `/proc/sys/kernel/random/boot_id`): after a reboot a pid is
//! someone else's.

use super::key::Key;
use crate::session::reopen::launch::Launch;
use nova_core::{Rect, WindowState};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct File {
    /// The boot the windows known by their process belong to.
    #[serde(default)]
    pub boot: String,
    /// The desktop each monitor showed, by connector name.
    #[serde(default)]
    pub outputs: BTreeMap<String, usize>,
    #[serde(default)]
    pub windows: Vec<Entry>,
    /// The xdg-session-management sessions clients made, and when each was
    /// last used (seconds since the epoch).
    #[serde(default)]
    pub sessions: BTreeMap<String, u64>,
    /// The `nova-hold` of the session that wrote it ([`crate::session::reopen::hold`]):
    /// programs are started again after a restart within that session only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<String>,
    /// Programs NovaOS started that a restart starts again ([`crate::session::reopen`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<Launch>,
}

/// Where a window was.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub key: Key,
    /// The monitor's connector name; none: the one it opens on.
    #[serde(default)]
    pub output: Option<String>,
    pub workspace: usize,
    /// Its frame while floating, `[x, y, w, h]` in the shared logical space,
    /// as snapshots before [`Self::on_screen`] kept it (and still write it,
    /// for an older NovaOS to read); none: wherever it opens.
    #[serde(default)]
    pub frame: Option<[f32; 4]>,
    /// The same frame from the top left of its monitor's screen, as the
    /// domain keeps a window's place on a monitor that went away: the
    /// monitor may be placed elsewhere next time, or have another mode or
    /// scale. Read first; none in an older snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_screen: Option<[f32; 4]>,
    #[serde(default)]
    pub state: State,
    /// What it goes back to when it leaves fullscreen.
    #[serde(default)]
    pub restore: State,
    /// It was a tab of a window ([`super::tabs`]); none: a window of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab: Option<super::tabs::Tab>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Floating,
    Maximized,
    Fullscreen,
}

impl From<WindowState> for State {
    fn from(s: WindowState) -> Self {
        match s {
            WindowState::Floating => State::Floating,
            WindowState::Maximized => State::Maximized,
            WindowState::Fullscreen => State::Fullscreen,
        }
    }
}

/// Where an entry's floating frame is kept.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Frame {
    /// From the top left of its monitor's screen.
    OnScreen(Rect),
    /// In the shared logical space (an older snapshot).
    Shared(Rect),
}

fn rect([x, y, w, h]: [f32; 4]) -> Option<Rect> {
    Some(Rect::new(x, y, w, h)).filter(|r| r.w > 0.0 && r.h > 0.0)
}

impl Entry {
    /// Its floating frame, as this snapshot kept it; none for an empty one.
    pub fn frame(&self) -> Option<Frame> {
        match self.on_screen.and_then(rect) {
            Some(r) => Some(Frame::OnScreen(r)),
            None => self.frame.and_then(rect).map(Frame::Shared),
        }
    }
}

impl File {
    /// What `text` holds for `boot`: windows known by a process of another
    /// boot are dropped. A broken file is no snapshot.
    pub fn read(text: &str, boot: &str) -> Self {
        let mut file: File = serde_json::from_str(text).unwrap_or_else(|err| {
            tracing::warn!(%err, "ignoring a broken layout snapshot");
            File::default()
        });
        if file.boot != boot {
            file.windows.retain(|e| !matches!(e.key, Key::App { .. }));
            // Its processes were another boot's.
            file.apps.clear();
        }
        file.boot = boot.to_owned();
        file
    }

    /// Sessions not used since `before` go, with their windows: the
    /// protocol leaves how long they live to the compositor
    /// ([`super::sessions::KEEP`]).
    pub fn forget_sessions_before(&mut self, before: u64) {
        self.sessions.retain(|_, used| *used >= before);
        let sessions = &self.sessions;
        self.windows.retain(|e| match &e.key {
            Key::Session { session, .. } => sessions.contains_key(session),
            _ => true,
        });
    }

    /// The terminals' desktops of `terminals.json`, as the snapshot that
    /// replaced it keeps them (read once, while there is no snapshot).
    pub fn from_terminals(text: &str, boot: &str) -> Self {
        let desks: BTreeMap<String, usize> = serde_json::from_str(text).unwrap_or_default();
        let windows = desks
            .into_iter()
            .map(|(session, workspace)| Entry { key: Key::Terminal { session }, output: None, workspace, frame: None, on_screen: None, state: State::Floating, restore: State::Floating, tab: None })
            .collect();
        File { boot: boot.to_owned(), outputs: BTreeMap::new(), windows, sessions: BTreeMap::new(), ..Default::default() }
    }
}

/// The snapshot left in `path`, else what `terminals` had; none at all on
/// a first start.
pub fn load(path: &Path, terminals: &Path, boot: &str) -> File {
    match std::fs::read_to_string(path) {
        Ok(text) => File::read(&text, boot),
        Err(_) => std::fs::read_to_string(terminals).map(|t| File::from_terminals(&t, boot)).unwrap_or_else(|_| File { boot: boot.to_owned(), ..File::default() }),
    }
}

/// This boot's id; empty where the kernel does not say (windows known by a
/// process are then never taken for another boot's: see [`File::read`]).
pub fn boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").map(|s| s.trim().to_owned()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: Key) -> Entry {
        Entry { key, output: Some("HDMI-A-1".into()), workspace: 2, frame: Some([10.0, 20.0, 800.0, 600.0]), on_screen: Some([10.0, 20.0, 800.0, 600.0]), state: State::Maximized, restore: State::Floating, tab: None }
    }

    #[test]
    fn a_snapshot_reads_back_and_a_reboot_forgets_processes() {
        let file = File {
            boot: "b1".into(),
            outputs: [("HDMI-A-1".to_owned(), 3)].into(),
            windows: vec![entry(Key::Terminal { session: "1".into() }), entry(Key::App { pid: 4, app_id: "nova-files".into(), nth: 0 })],
            sessions: BTreeMap::new(),
            hold: Some("77:1234".into()),
            apps: vec![Launch { pid: 4, start: 99, name: "Браузер".into(), how: crate::session::reopen::launch::How::Browser, workspace: 1 }],
        };
        let text = serde_json::to_string(&file).unwrap();
        assert_eq!(File::read(&text, "b1"), file);
        let rebooted = File::read(&text, "b2");
        assert_eq!(rebooted.windows, vec![entry(Key::Terminal { session: "1".into() })], "terminals come back after a reboot, pids do not");
        assert!(rebooted.apps.is_empty(), "nor do the programs to start again: their processes were another boot's");
        assert_eq!(rebooted.boot, "b2");
        assert_eq!(File::read("{broken", "b1"), File { boot: "b1".into(), ..File::default() });
    }

    #[test]
    fn the_terminals_file_it_replaced_is_taken_over() {
        let file = File::from_terminals(r#"{"3": 2, "7": 0}"#, "b");
        assert_eq!(file.windows.len(), 2);
        assert_eq!((&file.windows[0].key, file.windows[0].workspace, file.windows[0].frame), (&Key::Terminal { session: "3".into() }, 2, None));
    }

    #[test]
    fn sessions_unused_for_long_go_with_their_windows() {
        let s = |id: &str| entry(Key::Session { session: id.into(), name: "main".into() });
        let mut file = File { windows: vec![s("old"), s("new"), entry(Key::Terminal { session: "1".into() })], sessions: [("old".to_owned(), 10), ("new".to_owned(), 100)].into(), ..File::default() };
        file.forget_sessions_before(50);
        assert_eq!(file.sessions.keys().collect::<Vec<_>>(), ["new"]);
        assert_eq!(file.windows, vec![s("new"), entry(Key::Terminal { session: "1".into() })]);
    }

    #[test]
    fn an_empty_frame_is_no_frame() {
        let mut e = entry(Key::Terminal { session: "1".into() });
        assert_eq!(e.frame(), Some(Frame::OnScreen(Rect::new(10.0, 20.0, 800.0, 600.0))));
        e.on_screen = Some([0.0, 0.0, 0.0, 10.0]);
        assert_eq!(e.frame(), Some(Frame::Shared(Rect::new(10.0, 20.0, 800.0, 600.0))), "an older snapshot's frame then");
        e.frame = Some([0.0, 0.0, 0.0, 10.0]);
        assert_eq!(e.frame(), None);
    }

    #[test]
    fn an_older_snapshot_reads_and_an_older_nova_reads_this_one() {
        // A snapshot written before frames were kept per monitor.
        let old = r#"{"boot":"b","outputs":{"DP-1":1},"windows":[{"key":{"kind":"terminal","session":"1"},"output":"DP-1","workspace":1,"frame":[2000.0,100.0,700.0,500.0],"state":"floating"}]}"#;
        let file = File::read(old, "b");
        assert_eq!(file.windows[0].frame(), Some(Frame::Shared(Rect::new(2000.0, 100.0, 700.0, 500.0))));
        // This one keeps the frame in the shared space too, where an older NovaOS looks.
        let text = serde_json::to_string(&File { windows: vec![entry(Key::Terminal { session: "1".into() })], ..File::default() }).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["windows"][0]["frame"], serde_json::json!([10.0, 20.0, 800.0, 600.0]));
        assert_eq!(v["windows"][0]["on_screen"], serde_json::json!([10.0, 20.0, 800.0, 600.0]));
    }
}
