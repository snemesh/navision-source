// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! What a window is known by across a restart of NovaOS, by how it comes
//! back: a terminal by its `nova-keeper` session (a new foot on the same
//! session), Claude by its profile's desktop (a new process on the same
//! profile), and anything else that reconnects — NovaOS's own apps, Qt 6 —
//! by its process and app id: the same process comes back with the same
//! windows. Several windows of one process or profile are told apart by the
//! order they opened in, which is the order they open again in.
//!
//! The title is not a key: it changes (a browser's tab, a terminal's path),
//! and app id with title guesses wrong exactly when an app has several
//! windows (docs/UPDATES.md §4b).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Key {
    /// `nova-term-<session>`: one window per session.
    Terminal { session: String },
    /// The `nth` window of Claude's profile of desktop `desk`.
    Claude { desk: usize, nth: usize },
    /// The `nth` window with `app_id` of process `pid` (of this boot).
    App { pid: u32, app_id: String, nth: usize },
    /// The window a client named `name` in its xdg-session-management
    /// session `session`: it comes back by that name, in a new process too.
    Session { session: String, name: String },
}

/// Who a window is, as far as a key needs: its app id, its client's
/// process, and the desktop of Claude's profile when it is Claude.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub app_id: String,
    pub pid: Option<u32>,
    pub claude: Option<usize>,
}

/// Counts the windows of each process or profile as they open, to number
/// them.
#[derive(Debug, Default)]
pub struct Counter(HashMap<(Option<u32>, Option<usize>, String), usize>);

impl Counter {
    /// The key of the next window of `who`; `None` for a window that does
    /// not come back on its own (no process to know it by).
    pub fn key(&mut self, who: &Who) -> Option<Key> {
        if let Some(session) = crate::session::term_desks::session(&who.app_id) {
            return Some(Key::Terminal { session: session.to_owned() });
        }
        let group = match who.claude {
            Some(desk) => (None, Some(desk), String::new()),
            None => (Some(who.pid?), None, who.app_id.clone()),
        };
        let nth = self.0.entry(group).or_default();
        let key = match who.claude {
            Some(desk) => Key::Claude { desk, nth: *nth },
            None => Key::App { pid: who.pid?, app_id: who.app_id.clone(), nth: *nth },
        };
        *nth += 1;
        Some(key)
    }
}

/// Renumbers the keys of the windows open now, given in the order they
/// opened, as the next run numbers them: it counts only the windows that
/// come back, and a window closed in this run never comes back, so its
/// number is no one's. Without this a window opened after a closed one
/// kept the closed one's successor number, found no place after a restart
/// and left its own to the process's next window.
pub fn renumber<'a>(open: impl Iterator<Item = &'a mut Key>) {
    let mut seen: HashMap<(Option<u32>, Option<usize>, String), usize> = HashMap::new();
    for key in open {
        let (group, nth) = match key {
            Key::Claude { desk, nth } => ((None, Some(*desk), String::new()), nth),
            Key::App { pid, app_id, nth } => ((Some(*pid), None, app_id.clone()), nth),
            Key::Terminal { .. } | Key::Session { .. } => continue,
        };
        let next = seen.entry(group).or_default();
        *nth = *next;
        *next += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(app_id: &str, pid: Option<u32>, claude: Option<usize>) -> Who {
        Who { app_id: app_id.into(), pid, claude }
    }

    #[test]
    fn windows_of_one_process_are_numbered_in_the_order_they_open() {
        let mut c = Counter::default();
        assert_eq!(c.key(&who("nova-files", Some(7), None)), Some(Key::App { pid: 7, app_id: "nova-files".into(), nth: 0 }));
        assert_eq!(c.key(&who("nova-editor", Some(7), None)), Some(Key::App { pid: 7, app_id: "nova-editor".into(), nth: 0 }), "by app id too");
        assert_eq!(c.key(&who("nova-files", Some(7), None)), Some(Key::App { pid: 7, app_id: "nova-files".into(), nth: 1 }));
        assert_eq!(c.key(&who("nova-files", Some(8), None)), Some(Key::App { pid: 8, app_id: "nova-files".into(), nth: 0 }));
        assert_eq!(c.key(&who("x", None, None)), None, "without a process nothing knows it again");
    }

    #[test]
    fn terminals_go_by_session_and_claude_by_profile() {
        let mut c = Counter::default();
        assert_eq!(c.key(&who("nova-term-3", Some(9), None)), Some(Key::Terminal { session: "3".into() }));
        assert_eq!(c.key(&who("Claude", Some(5), Some(2))), Some(Key::Claude { desk: 2, nth: 0 }));
        assert_eq!(c.key(&who("Claude", Some(6), Some(2))), Some(Key::Claude { desk: 2, nth: 1 }), "a new process on the same profile");
    }

    #[test]
    fn keys_read_back_as_written() {
        for key in [Key::Terminal { session: "1".into() }, Key::Claude { desk: 0, nth: 1 }, Key::App { pid: 4, app_id: "a".into(), nth: 0 }, Key::Session { session: "s".into(), name: "main".into() }] {
            let json = serde_json::to_string(&key).unwrap();
            assert_eq!(serde_json::from_str::<Key>(&json).unwrap(), key, "{json}");
        }
    }

    #[test]
    fn a_window_opened_after_a_closed_one_keeps_its_key_across_a_restart() {
        // This run: process 7 opens A, closes it, opens B; Claude on desk 1
        // the same. Only B of each is open when the snapshot is written.
        let mut run = Counter::default();
        let _closed = run.key(&who("nova-files", Some(7), None));
        let _closed_claude = run.key(&who("Claude", Some(5), Some(1)));
        let mut open = vec![run.key(&who("nova-files", Some(7), None)).unwrap(), run.key(&who("Claude", Some(5), Some(1))).unwrap(), run.key(&who("nova-files", Some(7), None)).unwrap()];
        renumber(open.iter_mut());
        // The next run: the same windows come back, numbered from the start.
        let mut next = Counter::default();
        let back: Vec<Key> = [who("nova-files", Some(7), None), who("Claude", Some(6), Some(1)), who("nova-files", Some(7), None)].iter().map(|w| next.key(w).unwrap()).collect();
        assert_eq!(open, back, "each window finds its own place");
    }

    #[test]
    fn renumbering_leaves_terminals_and_named_windows_alone() {
        let mut open = vec![Key::Terminal { session: "3".into() }, Key::Session { session: "s".into(), name: "main".into() }, Key::App { pid: 4, app_id: "a".into(), nth: 2 }];
        renumber(open.iter_mut());
        assert_eq!(open, [Key::Terminal { session: "3".into() }, Key::Session { session: "s".into(), name: "main".into() }, Key::App { pid: 4, app_id: "a".into(), nth: 0 }]);
    }
}
